use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use reqwest::blocking::Client;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};
use tempfile::NamedTempFile;
use zip::ZipArchive;

const MAX_DOWNLOAD: u64 = 512 * 1024 * 1024;
const MAX_MEMBER: u64 = 192 * 1024 * 1024;
const NR_DLL: &str = "nvngx_dlssnr.dll";
// Only the pinned NR archive and its two known DLLs need higher limits.
const NR_ARCHIVE_SIZE: u64 = 745_405_590;
const NR_MAX_MEMBER: u64 = 276_162_560;

#[cfg(windows)]
const NR_ARCHIVE: Source = Source::Archive {
    url: "https://github.com/ShyVortex/dlss-unlocked/releases/download/NR-v0.10.11/dlss-unlocked-standalone-NR-v0.10.11.zip",
    pin: Some("ccdaeed76f8a1cf4247909b11635b79aa23a727012a7baf867c8b4796f7488e4"),
};

struct Member {
    name: &'static str,
    in_archive: &'static str,
    sha256: &'static str,
    /// Only an option of the package needs it: an install without it (from before Tequila took it) is whole.
    optional: bool,
}

impl Member {
    fn size_limit(&self) -> u64 {
        if self.name == NR_DLL {
            NR_MAX_MEMBER
        } else {
            MAX_MEMBER
        }
    }

    const fn new(name: &'static str, in_archive: &'static str, sha256: &'static str) -> Self {
        Self {
            name,
            in_archive,
            sha256,
            optional: false,
        }
    }

    const fn optional(self) -> Self {
        Self { optional: true, ..self }
    }
}

enum Source {
    Archive {
        url: &'static str,
        pin: Option<&'static str>,
    },
    Files {
        base: &'static str,
    },
    /// Its makers do not allow others to pass it on (apex-compute/ANR#9), so Tequila does not fetch or ship it: the player downloads it from `page` and imports it.
    ByHand {
        page: &'static str,
    },
}

struct Package {
    id: &'static str,
    title: &'static str,
    detail: &'static str,
    folder: &'static str,
    source: Source,
    members: &'static [Member],
}

impl Package {
    fn is_nr(&self) -> bool {
        matches!(self.id, "dlss-nr" | "dlss-nr-compat")
    }

    fn is_optional(&self) -> bool {
        self.is_nr() || self.by_hand().is_some() || matches!(self.id, "virage" | "optiscaler" | "optiscaler-f5" | "dlssg-to-xefg")
    }

    fn by_hand(&self) -> Option<&'static str> {
        match self.source {
            Source::ByHand { page } => Some(page),
            _ => None,
        }
    }

    fn download_limit(&self) -> u64 {
        if self.is_nr() {
            NR_ARCHIVE_SIZE
        } else {
            MAX_DOWNLOAD
        }
    }
}

/// ANR 0.2.0: all of the `bin` folder of its SDK zip but D3D12Core.dll (Tequila has its own). The player brings it.
macro_rules! anr {
    ($name:literal, $sha256:literal) => {
        Member::new($name, concat!("anr-sdk-windows-x64-0.2.0/bin/", $name), $sha256)
    };
}
const ANR_MEMBERS: &[Member] = &[
    anr!("adapters/pack.nrx", "c3e921cff62c8c6b39b7eb0ca33f18e75aeef5f894956e9098159921713922f1"),
    anr!("anr.dll", "0faa2e94de14fb200ca7e30bff7765d2bb9b44dc79099d47a71b9a5f5a67937a"),
    anr!("bridge/pack.nrx", "83ebf5ab60f8be9d17f2d4b8882f328720f90cab78fa47737b9d10653e309471"),
    anr!("kernels-d3d12/pack.nrx", "fd3a3f200aad77efb877a69ef50178b54496092e5ddc614b2a555232218d0bee"),
    anr!("kernels-portable/pack.nrx", "1910d51bcedfbe8aca53093aaf0f735026916361d2091ddd0803ae2d63853478"),
    anr!("kernels/pack.nrx", "f999b3758135686f4286433a8ce5d646a1a03d95b749da1b6f0fb6f798e0489f"),
    anr!("path_table.json", "18f9c1b27fd31770171e8c7c306fd87f4c835ba043f742e922ba24bfb1de163b"),
    anr!("programs/fg-lite-3840x2160-coopmat-nvidia-blackwell-pq10/pack.nrx", "7dad4ae9ca78604cbcd83b22201c99227cd7938d2652188a1c2a22698ac5c9bc"),
    anr!("programs/fg-lite-3840x2160-coopmat-nvidia-blackwell-scrgb16/pack.nrx", "cd413229e760913c3b9a42f41bcf2f969e0fd12325520a95c447fa5a4871394a"),
    anr!("programs/fg-lite-3840x2160-coopmat-nvidia-blackwell-srgb8/pack.nrx", "ae74f27d9bab04b2b04ca6c9e0926382db308b0aacc45f82b8cd245ae987a31d"),
    anr!("programs/fg-lite-any-coopmat-nvidia-blackwell-pq10/pack.nrx", "4ccf939a10fa30de7c1c33004a3e048695ecd7daad8e67c245854a8c35d8d82f"),
    anr!("programs/fg-lite-any-coopmat-nvidia-blackwell-scrgb16/pack.nrx", "8c8872319893f188934d9a9087f0d51004a923859be9e5ca5cc5cf6adefe1ccc"),
    anr!("programs/fg-lite-any-coopmat-nvidia-blackwell-srgb8/pack.nrx", "855b402167f1377732fa7a517431dc6ba1deac28d0dcd349e2f9f093018ef2d4"),
    anr!("programs/fg-lite-any-coopmat-pq10/pack.nrx", "fb1d5eefbeb84bbaebac3f64bb3b2a649ae36d94ed28fd34e313d845c5952e58"),
    anr!("programs/fg-lite-any-coopmat-scrgb16/pack.nrx", "512613d42b2fa27e6bd9339e952f12640d4f7a4d8a7aadd92e8a4cc4ef71d41b"),
    anr!("programs/fg-lite-any-coopmat-srgb8/pack.nrx", "c48873c42ba2c60b74809f80843b9814f22ae8743708756b9ee86eb9416604e4"),
    anr!("programs/fg-lite-any-cuda-pq10/pack.nrx", "1a64e47c39c111586e5f317e1d2cadb4fc76fbc38a3bfecff5962c2c4f06aedd"),
    anr!("programs/fg-lite-any-cuda-scrgb16/pack.nrx", "69115f54c76fb62d64220afdadb68f5eed909d6bf34636cc85ebb22cada66331"),
    anr!("programs/fg-lite-any-cuda-srgb8/pack.nrx", "47f8bf42ba1d629b7adfea28ee7d3c93307ad397d419e58876f1bc600d16ff7e"),
    anr!("programs/fg-lite-any-d3d12-linalg-pq10/pack.nrx", "6a3ff82395d4ad4021a13e6951295572c7907a9a3b0f67bba2d3af168ba7bf86"),
    anr!("programs/fg-lite-any-d3d12-linalg-scrgb16/pack.nrx", "1df4989384074b478bd91bb0ec41733dfcd1e165511ff657cbd7dbdd72a9e44b"),
    anr!("programs/fg-lite-any-d3d12-linalg-srgb8/pack.nrx", "f00642b638feabec5f99d5f42eb9d9f398b09f76418ae44485d7cdd1d774fa66"),
    anr!("programs/fg-lite-any-packed-pq10/pack.nrx", "3e82fde55c01c18010e11c3dab53c9e5c39fad38f87de8bdab77675ef60ba1a1"),
    anr!("programs/fg-lite-any-packed-scrgb16/pack.nrx", "5f1bed543b94648c643709b62930797fb69a740554ea108dfeda2db0b59dd5ed"),
    anr!("programs/fg-lite-any-packed-srgb8/pack.nrx", "70af7a94f5f3f6b536232f8e8566cce3603a419e42e1d47493ff33de8ff614e3"),
    anr!("programs/fg-lite-any-portable-amd-rdna4-pq10/pack.nrx", "52f3ed21cbb93481a9ed416c53c79fa0c1bb82847e7e4191ffbdd87a2a38e93f"),
    anr!("programs/fg-lite-any-portable-amd-rdna4-scrgb16/pack.nrx", "1cd185d86b859ecc46777a82279e5ffe143f231185a2d4c088ed21d2e03383b7"),
    anr!("programs/fg-lite-any-portable-amd-rdna4-srgb8/pack.nrx", "19284ef4b77ae99035f15ab6c816b804a8f1dc8cda69251a8e299c233f9d46d5"),
    anr!("programs/fg-lite-any-portable-linalg-pq10/pack.nrx", "02a673e827240dc9585be50b3451e82b934b045a1fa299f2c33668d43c7e690a"),
    anr!("programs/fg-lite-any-portable-linalg-scrgb16/pack.nrx", "0140a3ef7adee3a6a9cb0d879edce370eec6551372afb07163763c0593335ef5"),
    anr!("programs/fg-lite-any-portable-linalg-srgb8/pack.nrx", "d5d2b756cf3ed85effa0d6c3286456b5dac296c65489c2a0242fb34bb100163e"),
    anr!("programs/fg-lite-any-portable-pq10/pack.nrx", "256952b905be6109f24dee0b2a4c8e27e9d25ed453ac704d87b51ad17006ed38"),
    anr!("programs/fg-lite-any-portable-scrgb16/pack.nrx", "a08df8e531511a4b0b787578475ddd6dffab50ae62cac67276308ca718064d12"),
    anr!("programs/fg-lite-any-portable-srgb8/pack.nrx", "59a5fdb902452c52b5cf53784411730fa8e949a223edebea903d960b600a12ab"),
    anr!("programs/fg-lite-any-portable-xmx-pq10/pack.nrx", "b08fd17ff7cd5d8cfc8c992b47a827ba1433d234a871b5b79907785661a75aeb"),
    anr!("programs/fg-lite-any-portable-xmx-scrgb16/pack.nrx", "de35628343b4b779a65d0fd2b36c98552395efd5003332f4453353141baa986a"),
    anr!("programs/fg-lite-any-portable-xmx-srgb8/pack.nrx", "2a750a78247749bf4f808af5f9375f8fba64141acc76950335509f4b042015a2"),
    anr!("programs/fg-lite-any-portable-xmx8-pq10/pack.nrx", "b49a260b89ccd74a494f22bb1afb0ebe349b65f2fed5696dd2a7bd54227f1271"),
    anr!("programs/fg-lite-any-portable-xmx8-scrgb16/pack.nrx", "7a11d623af984d8064c3ecfbe76e7c9da6bee942d2ac319788f6ff1085402909"),
    anr!("programs/fg-lite-any-portable-xmx8-srgb8/pack.nrx", "f9ad0c1dfc705cae1ffe1a9ee50e4aed36ad9aaa013264e1ca0cf0246a20f423"),
    anr!("programs/rr-anr-rr-cuda-any/pack.nrx", "1cd9e442d129e4ae939353a31ebb906614bf225c84d8c879cbf4cde63430d674"),
    anr!("programs/rr-anr-rr-e4m3-khr-any/pack.nrx", "1a55c8358ed4ed9aa667703f21b788f0040aa8ea5bd458a857e2bf16cf3a401c"),
    anr!("programs/rr-anr-rr-e4m3-khr-k32-any/pack.nrx", "3bad51d3c0a002d4daff7c2a124a42d96c54e8e869ce4da3e79539ca1f4eb304"),
    anr!("programs/rr-anr-rr-linalg-any/pack.nrx", "8c614db10142f4182b42ecbdf30cfb206ff520a29f24b99df9324abe11e6677f"),
    anr!("programs/rr-anr-rr-xmx-any/pack.nrx", "adcc7d4ef6e752a11eaf4c78a3a00efb312722788f42a882c60f910fad927e4f"),
    anr!("programs/rr-anr-rr-xmx8-any/pack.nrx", "10c39d1d59e70eaca37839063315f469ab57175ddd89d283f16468f2cdb0631a"),
    anr!("programs/sr-anr-sr-cuda-any/pack.nrx", "e7a94f449a89368e00e9de6c260e5f50d6fb34c5a048657e8db79d30090bcaa5"),
    anr!("programs/sr-anr-sr-e4m3-khr-any/pack.nrx", "e3f051d26e342c077022ab2b935bf82984be2753a369b73d7851ce0655b7609f"),
    anr!("programs/sr-anr-sr-e4m3-khr-k32-any/pack.nrx", "f1590981c56727b24d3cf6d04194febfe46eda049c0442f4750b73716fab59f7"),
    anr!("programs/sr-anr-sr-linalg-any/pack.nrx", "8400d258a3c8bb76437a63511f81c0a9e1463222b67d1cad7889c8a71a41ebb4"),
    anr!("programs/sr-anr-sr-xmx-any/pack.nrx", "a46cc3820db82e97ba4bea34d1580cd93f455bbbd7e8dc98a9a00dcccc30f438"),
    anr!("programs/sr-anr-sr-xmx8-any/pack.nrx", "6a61dfb8118f9958740bcd6faf604c7441e88cd91d78775ac8331972462f1264"),
    anr!("size_table.json", "3552904c0ec0a8394191d91a5eb44a64c517b6f11b2bd4087246e4a4e1967621"),
];

const PACKAGES: &[Package] = &[
    Package {
        id: "agility",
        title: "Direct3D 12 Agility SDK 1.620.2",
        detail: "Microsoft’s Direct3D 12 runtime.",
        folder: "D3D12",
        source: Source::Archive {
            url: "https://api.nuget.org/v3-flatcontainer/microsoft.direct3d.d3d12/1.620.2/microsoft.direct3d.d3d12.1.620.2.nupkg",
            pin: None,
        },
        members: &[
            Member::new(
                "D3D12Core.dll",
                "build/native/bin/x64/D3D12Core.dll",
                "70A6D47D335B4A15180544C01A35B84474522A369DC582D85FE057313A3AEAA0",
            ),
            Member::new(
                "LICENSE.txt",
                "LICENSE.txt",
                "c30b054818f141f016901bbb6260069bed3bdb0ee30bbad52f389258ec1a50af",
            ),
        ],
    },
    Package {
        id: "sdl",
        title: "SDL3 3.4.20",
        detail: "Window and controller support.",
        folder: "",
        source: Source::Archive {
            url: "https://github.com/libsdl-org/SDL/releases/download/release-3.4.20/SDL3-3.4.20-win32-x64.zip",
            pin: None,
        },
        members: &[
            Member::new(
                "SDL3.dll",
                "SDL3.dll",
                "66844F10251CC1C10619ED5D8E4E3224F564900EE6D69BA87D63DE782ADDAE40",
            ),
            Member::new(
                "LICENSE.txt",
                "LICENSE.txt",
                "1c040b8271b37e5076359f8fd54240e371114112924d2df81ef87c7d6a1dfdfd",
            ),
        ],
    },
    Package {
        id: "dlss",
        title: "NVIDIA DLSS 310.9.16",
        detail: "DLSS upscaling for GeForce RTX.",
        folder: "dlss",
        source: Source::Files {
            base: "https://github.com/NVIDIA/DLSS/raw/9981c6350dc58c0ce21f024fd65e31e851c31689/lib/Windows_x86_64/rel",
        },
        members: &[Member::new(
            "nvngx_dlss.dll",
            "",
            "d00b5b0ab29c3ca101b70c3a5ecb3a01b7ef33766a3383a28a18623083e6123e",
        )],
    },
    Package {
        id: "dlss-rr",
        title: "NVIDIA DLSS Ray Reconstruction 310.9.16",
        detail: "DLSS Ray Reconstruction denoiser (nvngx_dlssd.dll) for GeForce RTX.",
        folder: "dlss",
        source: Source::Files {
            base: "https://github.com/NVIDIA/DLSS/raw/9981c6350dc58c0ce21f024fd65e31e851c31689/lib/Windows_x86_64/rel",
        },
        members: &[Member::new(
            "nvngx_dlssd.dll",
            "",
            "b49435ae346f227feafe7bbe937d88277ea0ee7323975ec06488f377fdb46cee",
        )],
    },
    Package {
        id: "dlss-latewarp",
        title: "NVIDIA Reflex 2 Frame Warp 310.7",
        detail: "Reduces camera input latency on RTX cards (optional).",
        folder: "dlss",
        source: Source::Files {
            base: "https://github.com/skuza-oss/vodka-runtimes/releases/download/latewarp-310.7",
        },
        members: &[Member::new(
            "nvngx_latewarp.dll",
            "",
            "4cd075c1602458f731480db39c8c84965fb15c36e77c5ecc3304a6c199a893d2",
        )],
    },
    // The two openNR 310.9.16 reference hashes identify the signed input and
    // unsigned FP16 output. Never put the latter on the NGX search path.
    #[cfg(windows)]
    Package {
        id: "dlss-nr",
        title: "DLSS 5 Neural Rendering 310.9.16 (RTX 50, NVIDIA-signed)",
        detail: "Experimental",
        folder: "dlss",
        source: NR_ARCHIVE,
        members: &[Member::new(
            NR_DLL,
            "OptiScaler/streamline/nvngx_dlssnr.dll",
            "2bc19bc09a7b89dd44f73e2ac0108fcc586e2154bdd0830f242f4f040e28789f",
        )],
    },
    #[cfg(windows)]
    Package {
        id: "dlss-nr-compat",
        title: "DLSS 5 Neural Rendering 310.9.16 (RTX 20/30/40, unsigned openNR)",
        detail: "Experimental",
        folder: "dlss-nr-compat",
        source: NR_ARCHIVE,
        members: &[Member::new(
            NR_DLL,
            NR_DLL,
            "cdfa6c1ec784867182164c7836f324f087b5c9f374d0c9fe46f54999feabf3ed",
        )],
    },
    Package {
        id: "dlss-int8",
        title: "DLSS INT8 Accelerator 0.4.3-bugfix2",
        detail: "Hardware INT8 Tensor Core acceleration for DLSS SR & Ray Reconstruction on GeForce RTX 20/30 (sdli1995/dlssg_for_sm86).",
        folder: "dlss-int8",
        source: Source::Archive {
            url: "https://github.com/sdli1995/dlssg_for_sm86/releases/download/0.4.3-bugfix2/dlssg-release-0.4.3-bugfix2-x64.zip",
            pin: Some("032735c063d372d52961ca4583d449fa2f800be74d5d6373da3ee9b574bc0860"),
        },
        members: &[
            // Use a private name so Windows only loads the DLL when VK requests it.
            Member::new(
                "dlssg_sm86.dll",
                "version.dll",
                "898190fe1521027cd6b3a2a881a2558a993be7dbf9c94ec90c6128e36f634a56",
            ),
            Member::new(
                "dlssg_sm86/backend/sm86_backend.dll",
                "dlssg_sm86/backend/sm86_backend.dll",
                "2e73ff16db16cf75bd9aecfdbe918520c112db4595572602bab0be311e472fdb",
            ),
            Member::new(
                "dlssg_sm86/kernels/fg_kernels.dll",
                "dlssg_sm86/kernels/fg_kernels.dll",
                "1b98a185873edefbfac0fbc2874b1da85289b84c963d340f87c7cc5e7eaff7b3",
            ),
            // `[FrameGeneration] Engine=XeSS` only.
            Member::new(
                "dlssg_sm86/xefg/xefg_kernels.dll",
                "dlssg_sm86/xefg/xefg_kernels.dll",
                "00bf4d9a07ba9e855c9af2cdf76037c55ed14ab42a19e7f78917413ca846e73f",
            )
            .optional(),
            Member::new(
                "dlssg_sm86/runtime/nvngx_dlssg.dll",
                "dlssg_sm86/runtime/nvngx_dlssg.dll",
                "cadee1aa6db3907babdc3285da2aebc4553d92b89c38ba3eae8abd8bba1bea72",
            ),
            Member::new(
                "dlssg_sm86/sr/nvngx_dlss.dll",
                "dlssg_sm86/sr/nvngx_dlss.dll",
                "858ccff96360c3098db9264cd6f13d04a027e09b6ce7ad5bbc297570e824b4f2",
            ),
            Member::new(
                "dlssg_sm86/sr/sr_kernels.dll",
                "dlssg_sm86/sr/sr_kernels.dll",
                "da77fb2ee39137145545511b68a179c85942b32615ddc615dcc4807a9c48801c",
            ),
            Member::new(
                "dlssg_sm86/rr/nvngx_dlssd.dll",
                "dlssg_sm86/rr/nvngx_dlssd.dll",
                "8be37e0da7a04852a84e45315f7d231ca59a3c3c71f6b4ea9680e883966b3cbf",
            ),
            Member::new(
                "dlssg_sm86/rr/rr_kernels.dll",
                "dlssg_sm86/rr/rr_kernels.dll",
                "66450c1e516c8341323adb95eb4b872b8165ee6bec0edc0c7919368c94d4cc7a",
            ),
            Member::new(
                "THIRD_PARTY_NOTICES.txt",
                "THIRD_PARTY_NOTICES.txt",
                "4963071aad4988b4b2323a35eb36ae0fbb23faba3d50be03cf0d85313f5206b9",
            ),
        ],
    },
    Package {
        id: "fsr",
        title: "AMD FidelityFX 2.4.0",
        detail: "FSR upscaling and universal 2× frame generation for any Direct3D 12 GPU.",
        folder: "fsr",
        source: Source::Files {
            base: "https://github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK/raw/7539ae8b6568ad29ed78a753404351daf3b5cca7/Kits/FidelityFX/signedbin",
        },
        members: &[
            Member::new(
                "amd_fidelityfx_loader_dx12.dll",
                "",
                "e2191d3c0828be45eb8affd4e3ec0378f2293adc345b772a7170edcf3b021ecb",
            ),
            Member::new(
                "amd_fidelityfx_upscaler_dx12.dll",
                "",
                "aad4fccccb29084a655f9a4f9f613bd22c8c03fb4a0f8840148cc6543b4ccace",
            ),
            Member::new(
                "amd_fidelityfx_framegeneration_dx12.dll",
                "",
                "e6843252f58b0341a0d80f6a20bc0d840643ee95bc48c22cac08745344577bb6",
            ),
        ],
    },
    Package {
        id: "xess",
        title: "Intel XeSS 3.0.2",
        detail: "XeSS Super Resolution and Frame Generation + XeLL (2× on NVIDIA/AMD, 2×–4× on Intel Arc).",
        folder: "xess",
        source: Source::Archive {
            url: "https://github.com/intel/xess/releases/download/v3.0.2/XeSS_SDK_3.0.2.zip",
            pin: Some("88b8a373f30e33f3558a77a93e634f11b8132fc3047ea1a8edeead32b8471990"),
        },
        members: &[
            Member::new(
                "libxess.dll",
                "bin/libxess.dll",
                "251659dd84a3e84de67c886a4186e01f3eca49b00641906fe38bb6b807e5d5b7",
            ),
            Member::new(
                "libxess_fg.dll",
                "bin/libxess_fg.dll",
                "ec5e0c65e075570c6ede72618bb666d0be0c2e10b2ea9762c0fe8cb8e375ab27",
            ),
            Member::new(
                "libxell.dll",
                "bin/libxell.dll",
                "d2030dcd694fda8f2ec7e044b13e6db8f0b56d4ba9113a5efad334e3f3ded8c7",
            ),
            Member::new(
                "LICENSE.txt",
                "LICENSE.txt",
                "784be42c39a4a4d03cf85d88e15e59d75828fca773ce45b8dbfffbd7eaf208df",
            ),
        ],
    },
    Package {
        id: "streamline",
        title: "NVIDIA Streamline 2.14.16",
        detail: "Native DLSS frame generation and Reflex; also required by the experimental OptiScaler XeFG route on AMD/Intel.",
        folder: "streamline",
        source: Source::Archive {
            url: "https://github.com/NVIDIA-RTX/Streamline/releases/download/v2.14.16/streamline-sdk-v2.14.16.zip",
            pin: Some("32041e51db0cab709a271b72a352281b690c2abbd669a827809401a5dd23956b"),
        },
        // Member pins come from the archive verified against the release pin above.
        members: &[
            Member::new(
                "sl.interposer.dll",
                "bin/x64/sl.interposer.dll",
                "b1d7395aebd7b9722841d64dcf7433680020b6a8e421f851c16d5ba0c2182edf",
            ),
            Member::new(
                "sl.common.dll",
                "bin/x64/sl.common.dll",
                "38eea3b4209afc455636ea372b5933d65fcc13becec6c84d101dcfc4d8648f75",
            ),
            Member::new(
                "sl.dlss_g.dll",
                "bin/x64/sl.dlss_g.dll",
                "3ed9538df724993bea8a050195a6a78b9c8c8a566d5b05ade477aab3c390e90f",
            ),
            Member::new(
                "sl.reflex.dll",
                "bin/x64/sl.reflex.dll",
                "443577e869352436ff7ec8f4d9c90418d3e95368436ce219261e0f4f07a38122",
            ),
            Member::new(
                "sl.pcl.dll",
                "bin/x64/sl.pcl.dll",
                "5698c38e722318681f215c9fe68e45b9bedd51378acc699d8eee26e961e57770",
            ),
            Member::new(
                "nvngx_dlssg.dll",
                "bin/x64/nvngx_dlssg.dll",
                "8d59d49b36410dd6b62fef2503a5871d347415bd85d943fa0848563a95dd50c7",
            ),
        ],
    },
    Package {
        id: "mfg",
        title: "Universal MFG-Unlocker 1.8.2",
        detail: "Unlocks native Streamline DLSS Frame Generation (2×–4×) on GeForce RTX 20/30/40 series (dashdogy/MFG-Unlocker).",
        folder: "mfg",
        source: Source::Archive {
            url: "https://github.com/dashdogy/MFG-Unlocker/releases/download/v1.8.2/MFGUnlocker-v1.8.2.zip",
            pin: Some("b8cd74e4aed75478e0a93e81e66c26fcb3e4ee22ea4533e3d95df4b2f16c1a35"),
        },
        members: &[Member::new(
            "MFGUnlocker.dll",
            "MFGUnlocker.dll",
            "b61d7f8441a369b2b2c795b73ed4a17d2ca379ed26ab48f45bd31c50a442089a",
        )],
    },
    Package {
        id: "optiscaler",
        title: "OptiScaler v10.0.1-pre1 (nightly-20261229)",
        detail: "Required bridge for OptiScaler XeSS Multi-Frame Generation (2×–6×) on NVIDIA, AMD, and Intel GPUs. Reuses the Intel XeSS runtime for libxess_fg.dll and libxell.dll.",
        // Distinct from `<root>\OptiScaler` because Windows paths are case-insensitive.
        folder: "optiscaler-runtime",
        source: Source::Archive {
            url: "https://github.com/optiscaler/OptiScaler-nightly/releases/download/nightly-20261229/OptiScaler_v10.0.1-pre1_20261229_17fca3b9.7z",
            pin: Some("b07906223ca32e9f596ad7f9c6fb774484904080483234e12a0069ca12ce36b2"),
        },
        members: &[Member::new(
            "OptiScaler.dll",
            "OptiScaler.dll",
            "7cb8b416d6dc4fab92845f2ff236f496e4eaa6852d37d9e305c5958f9f107c69",
        )],
    },
    Package {
        id: "optiscaler-f5",
        title: "OptiScaler-F5 v0.1.43 (Neural Rendering)",
        detail: "Experimental. OptiScaler with DLSS 5 Neural Rendering and its own menu (janblade/OptiScaler-F5-DLSSNR-Multipass), in place of OptiScaler v10. GeForce RTX only; also needs the DLSS 5 Neural Rendering runtime for your card.",
        folder: crate::optiscaler_xefg::F5_RUNTIME_FOLDER,
        source: Source::Archive {
            url: "https://github.com/janblade/OptiScaler-F5-DLSSNR-Multipass/releases/download/v0.1.43/v0.1.43-Optiscaler-F5.zip",
            pin: Some("405646d9a7d931cc841d3906ae92b15e2496edd0e3fdfaaf880fbe21b0edcbb5"),
        },
        members: &[
            Member::new(
                "OptiScaler.dll",
                "OptiScaler.dll",
                "eba329aadc20b72131cf80e414d832694aa279afceea41ac242217675bf23b26",
            ),
            Member::new(
                "nvngx.dll_dlssnr.dll",
                "nvngx.dll_dlssnr.dll",
                "49ed73826b844b900d7f5cf93098ce0801bbabb5dc417e4db4745ce7fe69d8a0",
            ),
            Member::new(
                "LICENSE",
                "LICENSE",
                "230184f60bae2feaf244f10a8bac053c8ff33a183bcc365b4d8b876d2b7f4809",
            ),
        ],
    },
    Package {
        id: "dlssg-to-xefg",
        title: "dlssg-to-xefg build-37",
        detail: "Custom OptiScaler plugin translating DLSS Frame Generation to Intel XeSS Multi-Frame Generation (2×–6×) across NVIDIA, AMD, and Intel GPUs (FakeMichau/dlssg-to-xefg).",
        folder: "dlssg-to-xefg",
        source: Source::Archive {
            url: "https://github.com/FakeMichau/dlssg-to-xefg/releases/download/build-37/dlssg-to-xefg-37.zip",
            pin: Some("58e57ba6f5ed555abafce7f237eb562f3a48371ad4c786391931e78240bdbc04"),
        },
        members: &[
            Member::new(
                "dlssg_to_xefg_intel_is_better.dll",
                "custom/dlssg-to-xefg/dlssg/dlssg_to_xefg_intel_is_better.dll",
                "b33753405d17fe92963ad09e829c07e47d9420da353def267921c20160f20064",
            ),
            Member::new(
                "LICENSE",
                "custom/dlssg-to-xefg/LICENSE",
                "230184f60bae2feaf244f10a8bac053c8ff33a183bcc365b4d8b876d2b7f4809",
            ),
        ],
    },
    Package {
        id: "virage",
        title: "VIrage Benchmark 1.0.0 (headless)",
        detail: "Optional headless benchmark harness for automated frame-time and flight-route runs (VIrage-bench, GPL-3.0-or-later).",
        folder: "benchmark",
        source: Source::Archive {
            url: "https://github.com/VIrage-bench/VIrage/releases/download/v1.0.0/virage-v1.0.0-headless-win-x64.zip",
            pin: Some("6349c732b1658376436b6b7ad213a1a1cd4df438bfdd2c5229542698dcdf62a0"),
        },
        members: &[
            Member::new(
                "VIrage.asi",
                "virage-v1.0.0-headless-win-x64/mods/VIrage.asi",
                "ea953503209a1b5439a56950408894ff0be76fbc5c580fc081c5ad9d2f63a5de",
            ),
            Member::new(
                "VIrage.ini",
                "virage-v1.0.0-headless-win-x64/mods/VIrage.ini",
                "70b32205be7cd9f186604aef0ec5001a4932542075fac8032e579d120fa5bafd",
            ),
            Member::new(
                "routes/city_30s_smoke.flight",
                "virage-v1.0.0-headless-win-x64/mods/routes/city_30s_smoke.flight",
                "0a3a569ce6c033fee7fdc938b4fc492ec44fbb6452ea429e578697fdc0446144",
            ),
            Member::new(
                "routes/city_60s.flight",
                "virage-v1.0.0-headless-win-x64/mods/routes/city_60s.flight",
                "56bf9d6b83588e68d36684f6568f7396e42b35069b304ebcf4ade03675946fbb",
            ),
            Member::new(
                "routes/city_60s_camera.flight",
                "virage-v1.0.0-headless-win-x64/mods/routes/city_60s_camera.flight",
                "5708de4a93ee5f671b8f7c61f3dbd3542f98de482ddda776e504e13e9857ac81",
            ),
            Member::new(
                "routes/city_60s_reverse.flight",
                "virage-v1.0.0-headless-win-x64/mods/routes/city_60s_reverse.flight",
                "57f74de33bc9e59b72c8c89f75bca0094092908f48b20b5dbb9cf4ff3c7bc825",
            ),
            Member::new(
                "routes/city_brickell_50kmh_60s.flight",
                "virage-v1.0.0-headless-win-x64/mods/routes/city_brickell_50kmh_60s.flight",
                "1879932d86826eb29dafc4885ddccafe11d7f471555af034e8636dfa0c9c81f8",
            ),
            Member::new(
                "routes/night_fog_60s.flight",
                "virage-v1.0.0-headless-win-x64/mods/routes/night_fog_60s.flight",
                "2716f2516b1d4d58278b041aae47e6b449e1fe1ec5846752ddc6c4465f74c720",
            ),
            Member::new(
                "routes/static_gpu_30s.flight",
                "virage-v1.0.0-headless-win-x64/mods/routes/static_gpu_30s.flight",
                "480e1ef9f956259be6baff56842b1c714cec2a702974262862554c2d85ae1298",
            ),
            Member::new(
                "LICENSE",
                "virage-v1.0.0-headless-win-x64/LICENSE",
                "3972dc9744f6499f0f9b2dbf76696f2ae7ad8af9b23dde66d6af86c9dfb36986",
            ),
        ],
    },
    Package {
        id: "anr",
        title: "ANR 0.2.0 (Apex Neural Rendering)",
        detail: "Neural upscaling, ray reconstruction and frame generation by Apex Compute.",
        folder: "anr",
        source: Source::ByHand { page: "https://github.com/apex-compute/ANR/releases/tag/v0.2.0" },
        members: ANR_MEMBERS,
    },
];

#[derive(Clone, Copy, PartialEq, Serialize)]
enum State {
    Verified,
    Installed,
    Missing,
}

#[derive(Serialize)]
pub struct Status {
    id: &'static str,
    title: &'static str,
    detail: &'static str,
    folder: &'static str,
    status: State,
    /// Tequila never downloads it: the page offers where to get it instead of Install.
    by_hand: bool,
    /// How many files the package needs.
    files: usize,
    missing: Vec<&'static str>,
    mismatched: Vec<&'static str>,
    /// Files only an option needs that are not there.
    extras: Vec<&'static str>,
}

#[derive(Clone, Serialize)]
pub struct Progress<'a> {
    id: &'static str,
    #[serde(skip)]
    pub title: &'static str,
    message: &'a str,
    pub bytes: u64,
    pub total: Option<u64>,
}

/// Who hears of the progress: the page, or RecompLauncher ([`crate::prepare`]).
type Tell<'a> = &'a dyn Fn(Progress);

fn page(app: &AppHandle) -> impl Fn(Progress) {
    move |progress| {
        let _ = app.emit("runtime-progress", progress);
    }
}

fn progress(tell: Tell, package: &Package, message: &str, bytes: u64, total: Option<u64>) {
    tell(Progress { id: package.id, title: package.title, message, bytes, total });
}

fn hash(source: impl Read, limit: u64) -> Result<String> {
    let mut hash = Sha256::new();
    let bytes = std::io::copy(&mut source.take(limit + 1), &mut hash)?;
    ensure!(bytes <= limit, "File exceeds the download limit");
    Ok(format!("{:x}", hash.finalize()))
}

fn verify(actual: &str, expected: &str, file: &str) -> Result<()> {
    ensure!(
        actual.eq_ignore_ascii_case(expected),
        "SHA-256 mismatch for {file}. Expected {expected}, received {actual}"
    );
    Ok(())
}

fn status(root: &Path, package: &Package) -> Status {
    let dir = root.join(package.folder);
    let mut missing = Vec::new();
    let mut mismatched = Vec::new();
    let mut extras = Vec::new();
    for member in package.members {
        let file = dir.join(member.name);
        if !file.is_file() {
            if member.optional { extras.push(member.name) } else { missing.push(member.name) }
        } else if !File::open(file)
            .ok()
            .and_then(|file| hash(file, member.size_limit()).ok())
            .is_some_and(|actual| actual.eq_ignore_ascii_case(member.sha256))
        {
            mismatched.push(member.name);
        }
    }
    let status = if !missing.is_empty() {
        State::Missing
    } else if !mismatched.is_empty() {
        State::Installed
    } else {
        State::Verified
    };
    Status {
        id: package.id,
        title: package.title,
        detail: package.detail,
        folder: package.folder,
        status,
        by_hand: package.by_hand().is_some(),
        files: package.members.iter().filter(|file| !file.optional).count(),
        missing,
        mismatched,
        extras,
    }
}

pub fn list(root: Option<&Path>) -> Vec<Status> {
    PACKAGES
        .iter()
        .map(|package| {
            if let Some(root) = root {
                status(root, package)
            } else {
                Status {
                    id: package.id,
                    title: package.title,
                    detail: package.detail,
                    folder: package.folder,
                    status: State::Missing,
                    by_hand: package.by_hand().is_some(),
                    files: package.members.iter().filter(|file| !file.optional).count(),
                    missing: package.members.iter().filter(|file| !file.optional).map(|file| file.name).collect(),
                    mismatched: Vec::new(),
                    extras: package.members.iter().filter(|file| file.optional).map(|file| file.name).collect(),
                }
            }
        })
        .collect()
}

const NETWORK_HINT: &str = "Check your firewall, DNS, VPN, or proxy settings and try again.";
const RETRY_DELAYS: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(2)];

/// A download failure that another attempt may get past.
#[derive(Debug)]
struct Transient(String);

impl std::fmt::Display for Transient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Transient {}

/// Runs `attempt` up to three times while it fails with [`Transient`].
fn with_retry<T>(mut pause: impl FnMut(Duration), mut attempt: impl FnMut() -> Result<T>) -> Result<T> {
    for delay in RETRY_DELAYS {
        match attempt() {
            Err(error) if error.is::<Transient>() => pause(delay),
            done => return done,
        }
    }
    attempt().map_err(|error| {
        if error.is::<Transient>() {
            anyhow!("{error}. {NETWORK_HINT}")
        } else {
            error
        }
    })
}

fn request_error(error: reqwest::Error, name: &str) -> anyhow::Error {
    let transient = error.is_connect()
        || error.is_timeout()
        || error.is_request()
        || error.is_body()
        || error.status().is_some_and(|status| status.is_server_error());
    let error = anyhow::Error::new(error).context(format!("Downloading {name}"));
    if transient {
        Transient(format!("{error:#}")).into()
    } else {
        error
    }
}

/// Turns a failed file operation on `path` into an error that names it.
pub(crate) fn file_error(path: &Path) -> impl FnOnce(std::io::Error) -> anyhow::Error {
    move |error| anyhow!(describe_access_denied(path, &error))
}

pub(crate) fn describe_access_denied(path: &Path, err: &std::io::Error) -> String {
    if err.raw_os_error() == Some(5) || err.kind() == std::io::ErrorKind::PermissionDenied {
        format!(
            "Access denied: {} ({err}). Close the game if it is running, check your antivirus quarantine/exclusions, and verify folder permissions.",
            path.display()
        )
    } else {
        format!("{}: {err}", path.display())
    }
}

fn download(
    tell: Tell,
    client: &Client,
    package: &Package,
    dir: &Path,
    url: &str,
    name: &str,
) -> Result<NamedTempFile> {
    with_retry(std::thread::sleep, || fetch(tell, client, package, dir, url, name))
}

fn fetch(
    tell: Tell,
    client: &Client,
    package: &Package,
    dir: &Path,
    url: &str,
    name: &str,
) -> Result<NamedTempFile> {
    let mut response = client
        .get(url)
        .send()
        .and_then(|response| response.error_for_status())
        .map_err(|error| request_error(error, name))?;
    let limit = package.download_limit();
    let total = response.content_length();
    ensure!(
        total.is_none_or(|bytes| bytes <= limit),
        "{name} exceeds the download size limit"
    );
    let mut file = NamedTempFile::new_in(dir).map_err(file_error(dir))?;
    let mut buffer = vec![0u8; 128 * 1024];
    let mut bytes = 0;
    let mut last = Instant::now();
    progress(tell, package, name, 0, total);
    loop {
        let read = response
            .read(&mut buffer)
            .map_err(|error| Transient(format!("Downloading {name}: {error}")))?;
        if read == 0 {
            break;
        }
        bytes += read as u64;
        ensure!(bytes <= limit, "{name} exceeds the download size limit");
        file.write_all(&buffer[..read]).map_err(file_error(dir))?;
        if last.elapsed() >= Duration::from_millis(100) {
            progress(tell, package, name, bytes, total);
            last = Instant::now();
        }
    }
    progress(tell, package, name, bytes, total);
    file.seek(SeekFrom::Start(0))?;
    Ok(file)
}

fn stage(mut source: impl Read, parent: &Path, member: &Member) -> Result<NamedTempFile> {
    // Stage on the runtime filesystem so persisting into a subdirectory is atomic.
    let mut output = NamedTempFile::new_in(parent).map_err(file_error(parent))?;
    let limit = member.size_limit();
    let bytes = std::io::copy(&mut source.by_ref().take(limit + 1), &mut output)?;
    ensure!(
        bytes <= limit,
        "{} exceeds the file size limit",
        member.name
    );
    output.seek(SeekFrom::Start(0))?;
    verify(&hash(&mut output, limit)?, member.sha256, member.name)?;
    output.as_file().sync_all()?;
    Ok(output)
}

type Staged<'a> = Vec<(&'a Member, NamedTempFile)>;

fn is_7z_archive(package: &Package) -> bool {
    matches!(package.source, Source::Archive { url, .. } if url.ends_with(".7z"))
}

fn extract_7z<'a>(
    archive: impl Read + Seek,
    parent: &Path,
    package: &'a Package,
) -> Result<Staged<'a>> {
    let mut reader = sevenz_rust2::ArchiveReader::new(archive, sevenz_rust2::Password::empty())
        .context("Opening the 7z runtime archive")?;
    let mut staged: Vec<Option<NamedTempFile>> = (0..package.members.len()).map(|_| None).collect();
    reader
        .for_each_entries(|entry, mut data| {
            let name = entry.name().replace('\\', "/");
            if let Some(index) = package
                .members
                .iter()
                .position(|member| member.in_archive.eq_ignore_ascii_case(&name))
            {
                let file = stage(&mut data, parent, &package.members[index])
                    .map_err(|err| sevenz_rust2::Error::Other(err.to_string().into()))?;
                staged[index] = Some(file);
            }
            Ok(true)
        })
        .context("Extracting the 7z runtime archive")?;
    package
        .members
        .iter()
        .zip(staged)
        .map(|(member, file)| {
            let file = file.with_context(|| format!("Finding {} in the runtime archive", member.in_archive))?;
            Ok((member, file))
        })
        .collect()
}

fn extract<'a>(
    mut archive: impl Read + Seek,
    parent: &Path,
    package: &'a Package,
) -> Result<Staged<'a>> {
    if let Source::Archive { pin: Some(pin), .. } = package.source {
        verify(
            &hash(&mut archive, package.download_limit())?,
            pin,
            "the runtime archive",
        )?;
        archive.seek(SeekFrom::Start(0))?;
    }
    if is_7z_archive(package) {
        return extract_7z(archive, parent, package);
    }
    let mut archive = ZipArchive::new(archive).context("Opening the runtime archive")?;
    package
        .members
        .iter()
        .map(|member| {
            let entry = archive
                .by_name(member.in_archive)
                .with_context(|| format!("Finding {} in the runtime archive", member.in_archive))?;
            Ok((member, stage(entry, parent, member)?))
        })
        .collect()
}

fn commit(dir: &Path, staged: Staged<'_>) -> Result<()> {
    for (member, file) in staged {
        let destination = dir.join(member.name);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent).map_err(file_error(parent))?;
        }
        file.persist(&destination)
            .map_err(|error| error.error)
            .map_err(file_error(&destination))
            .context("Installing a runtime file")?;
    }
    Ok(())
}

/// Reuse the runtime manifest for test packages. No other plug-ins or player results belong in an update.
pub(crate) fn benchmark_hash(name: &str) -> Option<&'static str> {
    let relative = name.strip_prefix("benchmark/")?;
    lookup("virage").ok()?.members.iter().find(|file| file.name == relative).map(|file| file.sha256)
}

fn lookup(id: &str) -> Result<&'static Package> {
    PACKAGES
        .iter()
        .find(|package| package.id == id)
        .context("Unknown runtime package")
}

// Keep the two NR directories distinct even if one is a junction to the
// other. Deny directory renames but allow staging and renaming files inside.
fn prepare_dir(root: &Path, package: &Package) -> Result<(PathBuf, Option<File>)> {
    let dir = root.join(package.folder);
    fs::create_dir_all(&dir).map_err(file_error(&dir))?;
    #[cfg(windows)]
    if package.is_nr() {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        use windows::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
            FILE_SHARE_READ, FILE_SHARE_WRITE,
        };
        let guard = File::options()
            .read(true)
            .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE).0)
            .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
            .open(&dir)?;
        let meta = guard.metadata()?;
        ensure!(
            meta.is_dir() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
            "Cannot install Neural Rendering into a linked directory"
        );
        // Also reject a link in the opposite direction, from the other
        // package to this otherwise ordinary directory.
        let other = root.join(if package.id == "dlss-nr" {
            "dlss-nr-compat"
        } else {
            "dlss"
        });
        ensure!(
            !other.try_exists()? || !same_file::is_same_file(&dir, other)?,
            "Neural Rendering requires separate runtime directories"
        );
        return Ok((dir, Some(guard)));
    }
    Ok((dir, None))
}

fn install_one(
    tell: Tell,
    client: &Client,
    root: &Path,
    package: &Package,
    current: &Status,
) -> Result<()> {
    let (dir, _guard) = prepare_dir(root, package)?;
    let staged = match package.source {
        Source::Archive { url, .. } => {
            let file = download(
                tell,
                client,
                package,
                &dir,
                url,
                if package.is_nr() {
                    "Downloading…"
                } else {
                    "Downloading official archive"
                },
            )?;
            progress(tell, package, "Verifying archive files", 0, None);
            extract(file, &dir, package)?
        }
        Source::Files { base } => {
            let mut staged = Vec::new();
            for member in package.members.iter().filter(|member| {
                [&current.missing, &current.mismatched, &current.extras].into_iter().any(|names| names.contains(&member.name))
            }) {
                let file = download(
                    tell,
                    client,
                    package,
                    &dir,
                    &format!("{base}/{}", member.name),
                    member.name,
                )?;
                staged.push((member, stage(file, &dir, member)?));
            }
            staged
        }
        Source::ByHand { .. } => return check_download_allowed(package),
    };
    progress(tell, package, "Installing verified files", 0, None);
    commit(&dir, staged)
}

fn bulk_packages_for(optiscaler_xefg_active: bool) -> impl Iterator<Item = &'static Package> {
    PACKAGES
        .iter()
        .filter(move |p| !p.is_optional() && !(optiscaler_xefg_active && p.id == "mfg"))
}

#[cfg(test)]
fn bulk_packages() -> impl Iterator<Item = &'static Package> {
    bulk_packages_for(false)
}

fn check_mfg_allowed(id: &str, optiscaler_xefg_active: bool) -> Result<()> {
    ensure!(
        !(optiscaler_xefg_active && id == "mfg"),
        "MFG-Unlocker cannot be installed while OptiScaler + dlssg-to-xefg MFG is enabled"
    );
    Ok(())
}

fn check_download_allowed(package: &Package) -> Result<()> {
    if let Some(page) = package.by_hand() {
        bail!(
            "Tequila does not download {}. Get it yourself at {page}, then press Import.",
            package.title
        );
    }
    Ok(())
}

fn client() -> Result<Client> {
    Ok(Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(900))
        .user_agent("LARP Launcher/0.1")
        .build()?)
}

/// Those of `ids` that have a file missing. Another version the player put there is none.
pub fn missing(root: &Path, ids: &[&'static str]) -> Vec<&'static str> {
    let is_missing = |id: &str| lookup(id).is_ok_and(|package| status(root, package).status == State::Missing);
    ids.iter().copied().filter(|id| is_missing(id)).collect()
}

/// Downloads one package without a page.
pub fn fetch_package(root: &Path, id: &str, tell: Tell) -> Result<()> {
    let package = lookup(id)?;
    // (RecompLauncher ends the step at once when the player cancels: what it was writing then is still there.)
    for left in fs::read_dir(root.join(package.folder)).into_iter().flatten().flatten() {
        if left.file_name().to_string_lossy().starts_with(".tmp") {
            let _ = fs::remove_file(left.path());
        }
    }
    install_one(tell, &client()?, root, package, &status(root, package))
}

pub fn install(app: &AppHandle, root: &Path, id: Option<&str>, optiscaler_xefg_active: bool) -> Result<()> {
    let tell = page(app);
    let client = client()?;
    if let Some(id) = id {
        check_mfg_allowed(id, optiscaler_xefg_active)?;
        let package = lookup(id)?;
        check_download_allowed(package)?;
        let current = status(root, package);
        if current.status != State::Verified || !current.extras.is_empty() {
            install_one(&tell, &client, root, package, &current)?;
        }
        return Ok(());
    }
    let mut errors = Vec::new();
    for package in bulk_packages_for(optiscaler_xefg_active) {
        let current = status(root, package);
        if current.status == State::Missing
            && let Err(error) = install_one(&tell, &client, root, package, &current)
        {
            errors.push(format!("{}: {error:#}", package.title));
        }
    }
    ensure!(errors.is_empty(), "{}", errors.join("\n"));
    Ok(())
}

pub fn import(app: &AppHandle, root: &Path, id: &str, files: &[PathBuf]) -> Result<()> {
    let package = lookup(id)?;
    ensure!(!files.is_empty(), "Choose at least one runtime file");
    let (dir, _guard) = prepare_dir(root, package)?;
    let mut staged = Vec::new();
    for file in files {
        let display = file
            .file_name()
            .context("Missing file name")?
            .to_string_lossy();
        progress(&page(app), package, &format!("Verifying {display}"), 0, None);
        let mut source = File::open(file).with_context(|| format!("Opening {}", file.display()))?;
        let actual = hash(&mut source, package.download_limit())?;
        source.seek(SeekFrom::Start(0))?;
        if let Some(member) = package
            .members
            .iter()
            .find(|member| actual.eq_ignore_ascii_case(member.sha256))
        {
            staged.push((member, stage(source, &dir, member)?));
        } else if matches!(package.source, Source::Archive { .. } | Source::ByHand { .. }) {
            staged.extend(extract(source, &dir, package).with_context(|| {
                format!(
                    "{} is not a verified file or archive for {}",
                    display, package.title
                )
            })?);
        } else {
            bail!(
                "SHA-256 mismatch: {display} does not match a file for {}",
                package.title
            );
        }
    }
    commit(&dir, staged)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_warp_uses_the_pinned_dlss_runtime() {
        let package = lookup("dlss-latewarp").unwrap();
        assert_eq!(package.folder, "dlss");
        assert_eq!(package.members.len(), 1);
        let member = &package.members[0];
        assert_eq!(member.name, "nvngx_latewarp.dll");
        assert_eq!(member.size_limit(), MAX_MEMBER);
        assert_eq!(package.download_limit(), MAX_DOWNLOAD);
        assert!(bulk_packages().any(|p| p.id == package.id));
        let temp = tempfile::tempdir().unwrap();
        assert!(stage(&b"invalid"[..], temp.path(), member).is_err());
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn nr_packages_are_explicit_only_and_pin_distinct_members() {
        let signed = lookup("dlss-nr").unwrap();
        let compat = lookup("dlss-nr-compat").unwrap();
        assert_eq!(
            signed.members[0].in_archive,
            "OptiScaler/streamline/nvngx_dlssnr.dll"
        );
        assert_eq!(compat.members[0].in_archive, "nvngx_dlssnr.dll");
        assert_ne!(signed.members[0].sha256, compat.members[0].sha256);
        assert!(bulk_packages().any(|p| p.id == "dlss"));
        for package in [signed, compat] {
            assert!(!bulk_packages().any(|p| p.id == package.id));
            assert_eq!(package.download_limit(), 745_405_590);
            assert!(package.members[0].size_limit() >= 276_162_560);
            let temp = tempfile::tempdir().unwrap();
            let (dir, _guard) = prepare_dir(temp.path(), package).unwrap();
            assert!(fs::rename(&dir, temp.path().join("moved")).is_err());
            let error = extract(std::io::Cursor::new(b"changed"), &dir, package)
                .err()
                .unwrap();
            assert!(error.to_string().contains("SHA-256 mismatch"));
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
            let fixture = NamedTempFile::new_in(&dir).unwrap();
            commit(&dir, vec![(&package.members[0], fixture)]).unwrap();
        }
        let int8 = lookup("dlss-int8").unwrap();
        assert_eq!(int8.download_limit(), MAX_DOWNLOAD);
        assert_eq!(int8.members[0].size_limit(), MAX_MEMBER);
    }

    #[cfg(windows)]
    #[test]
    fn nr_packages_reject_shared_directories() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        // Exercise directory identity without requiring symlink privileges.
        let alias = Package {
            id: "dlss-nr-compat",
            title: "Fixture",
            detail: "",
            folder: "dlss/.",
            source: NR_ARCHIVE,
            members: lookup("dlss-nr-compat").unwrap().members,
        };
        fs::create_dir(root.join("dlss")).unwrap();
        let error = prepare_dir(root, &alias).unwrap_err();
        assert!(error.to_string().contains("separate runtime directories"));
    }


    #[test]
    fn commit_creates_nested_runtime_directories() {
        let temp = tempfile::tempdir().unwrap();
        let member = Member::new(
            "dlssg_sm86/backend/sample.dll",
            "",
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        );
        let staged = stage(&b"abc"[..], temp.path(), &member).unwrap();
        commit(temp.path(), vec![(&member, staged)]).unwrap();
        assert_eq!(
            fs::read(temp.path().join(member.name)).unwrap().as_slice(),
            b"abc"
        );
    }

    #[test]
    fn mfg_unlocker_uses_the_pinned_v1_8_2_runtime() {
        let package = lookup("mfg").unwrap();
        assert_eq!(package.title, "Universal MFG-Unlocker 1.8.2");
        assert_eq!(package.folder, "mfg");
        match package.source {
            Source::Archive { url, pin } => {
                assert_eq!(
                    url,
                    "https://github.com/dashdogy/MFG-Unlocker/releases/download/v1.8.2/MFGUnlocker-v1.8.2.zip"
                );
                assert_eq!(
                    pin,
                    Some("b8cd74e4aed75478e0a93e81e66c26fcb3e4ee22ea4533e3d95df4b2f16c1a35")
                );
            }
            _ => panic!("expected archive source for mfg"),
        }
        assert_eq!(package.members.len(), 1);
        let member = &package.members[0];
        assert_eq!(member.name, "MFGUnlocker.dll");
        assert_eq!(member.in_archive, "MFGUnlocker.dll");
        assert_eq!(
            member.sha256,
            "b61d7f8441a369b2b2c795b73ed4a17d2ca379ed26ab48f45bd31c50a442089a"
        );
        assert_eq!(member.size_limit(), MAX_MEMBER);
        assert_eq!(package.download_limit(), MAX_DOWNLOAD);
    }

    #[test]
    fn virage_uses_the_pinned_v1_0_0_headless_runtime() {
        let package = lookup("virage").unwrap();
        assert_eq!(package.title, "VIrage Benchmark 1.0.0 (headless)");
        assert_eq!(package.folder, "benchmark");
        assert!(package.is_optional());
        assert!(!bulk_packages().any(|p| p.id == package.id));
        match package.source {
            Source::Archive { url, pin } => {
                assert_eq!(
                    url,
                    "https://github.com/VIrage-bench/VIrage/releases/download/v1.0.0/virage-v1.0.0-headless-win-x64.zip"
                );
                assert_eq!(
                    pin,
                    Some("6349c732b1658376436b6b7ad213a1a1cd4df438bfdd2c5229542698dcdf62a0")
                );
            }
            _ => panic!("expected archive source for virage"),
        }
        assert_eq!(package.members.len(), 10);
        assert!(package.members.iter().any(|m| {
            m.name == "VIrage.asi"
                && m.in_archive == "virage-v1.0.0-headless-win-x64/mods/VIrage.asi"
        }));
        assert!(package.members.iter().any(|m| {
            m.name == "VIrage.ini"
                && m.in_archive == "virage-v1.0.0-headless-win-x64/mods/VIrage.ini"
        }));
        assert!(package.members.iter().any(|m| {
            m.name == "LICENSE" && m.in_archive == "virage-v1.0.0-headless-win-x64/LICENSE"
        }));
        let routes: Vec<_> = package
            .members
            .iter()
            .filter(|m| m.name.starts_with("routes/") && m.name.ends_with(".flight"))
            .collect();
        assert_eq!(routes.len(), 7);
        for route in routes {
            assert_eq!(
                route.in_archive,
                format!("virage-v1.0.0-headless-win-x64/mods/{}", route.name)
            );
            assert_eq!(route.size_limit(), MAX_MEMBER);
        }
        assert_eq!(package.download_limit(), MAX_DOWNLOAD);

        let temp = tempfile::tempdir().unwrap();
        let (dir, _guard) = prepare_dir(temp.path(), package).unwrap();
        let error = extract(std::io::Cursor::new(b"tampered"), &dir, package)
            .err()
            .unwrap();
        assert!(error.to_string().contains("SHA-256 mismatch"));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);

        let route_member = Member::new(
            "routes/city_60s.flight",
            "",
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        );
        let staged = stage(&b"abc"[..], &dir, &route_member).unwrap();
        commit(&dir, vec![(&route_member, staged)]).unwrap();
        assert_eq!(
            fs::read(temp.path().join("benchmark/routes/city_60s.flight"))
                .unwrap()
                .as_slice(),
            b"abc"
        );
    }

    #[test]
    fn int8_installs_without_the_xess_kernels_stay_whole() {
        let int8 = lookup("dlss-int8").unwrap();
        let optional: Vec<_> = int8.members.iter().filter(|member| member.optional).collect();
        assert_eq!(optional.len(), 1);
        assert_eq!(optional[0].in_archive, "dlssg_sm86/xefg/xefg_kernels.dll");
        assert_eq!(optional[0].sha256, "00bf4d9a07ba9e855c9af2cdf76037c55ed14ab42a19e7f78917413ca846e73f");
        assert!(PACKAGES.iter().filter(|p| p.id != "dlss-int8").all(|p| p.members.iter().all(|m| !m.optional)));

        const FILES: [Member; 2] = [
            Member::new("a.dll", "", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
            Member::new("xefg/b.dll", "", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad").optional(),
        ];
        let package = Package { id: "t", title: "", detail: "", folder: "t", source: Source::Files { base: "" }, members: &FILES };
        let temp = tempfile::tempdir().unwrap();
        fs::create_dir_all(temp.path().join("t/xefg")).unwrap();
        let state = || status(temp.path(), &package);
        assert!(state().status == State::Missing && state().missing == ["a.dll"]);
        fs::write(temp.path().join("t/a.dll"), "abc").unwrap();
        assert!(state().status == State::Verified && state().missing.is_empty() && state().extras == ["xefg/b.dll"]);
        fs::write(temp.path().join("t/xefg/b.dll"), "other").unwrap();
        assert!(state().status == State::Installed && state().mismatched == ["xefg/b.dll"] && state().extras.is_empty());
        fs::write(temp.path().join("t/xefg/b.dll"), "abc").unwrap();
        assert!(state().status == State::Verified && state().extras.is_empty());
    }

    #[test]
    fn transient_downloads_are_retried_and_then_explained() {
        for succeeds_on in [2, 3] {
            let mut calls = 0;
            let mut pauses = Vec::new();
            let done = with_retry(
                |delay| pauses.push(delay),
                || {
                    calls += 1;
                    if calls < succeeds_on { Err(Transient("reset".into()).into()) } else { Ok(calls) }
                },
            );
            assert_eq!(done.unwrap(), succeeds_on);
            assert_eq!(pauses, RETRY_DELAYS[..succeeds_on - 1]);
        }
        let mut calls = 0;
        let error = with_retry(|_| {}, || -> Result<()> {
            calls += 1;
            Err(Transient("reset".into()).into())
        })
        .unwrap_err();
        assert_eq!(calls, 3);
        assert_eq!(error.to_string(), format!("reset. {NETWORK_HINT}"));
        calls = 0;
        let error = with_retry(|_| {}, || -> Result<()> {
            calls += 1;
            bail!("not found")
        })
        .unwrap_err();
        assert_eq!((calls, error.to_string().as_str()), (1, "not found"));
    }

    #[test]
    fn access_denied_names_the_path_and_what_to_do() {
        let path = Path::new("runtimes").join("library.dll");
        let message = describe_access_denied(&path, &std::io::Error::from_raw_os_error(5));
        assert!(message.contains(&path.display().to_string()), "{message}");
        assert!(message.contains("Close the game if it is running, check your antivirus quarantine/exclusions, and verify folder permissions."));
        let other = describe_access_denied(&path, &std::io::Error::other("disk full"));
        assert_eq!(other, format!("{}: disk full", path.display()));
    }

    #[test]
    fn invalid_runtime_file_never_replaces_an_installed_file() {
        let temp = tempfile::tempdir().unwrap();
        let old = temp.path().join("sample.dll");
        fs::write(&old, "original").unwrap();
        let member = Member::new(
            "sample.dll",
            "",
            "d00b5b0ab29c3ca101b70c3a5ecb3a01b7ef33766a3383a28a18623083e6123e",
        );
        assert!(stage("modified".as_bytes(), temp.path(), &member).is_err());
        assert_eq!(fs::read_to_string(old).unwrap(), "original");
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
    }

    #[test]
    fn optiscaler_and_dlssg_to_xefg_are_pinned_optional_and_suppress_mfg() {
        let opti = lookup("optiscaler").unwrap();
        let dtx = lookup("dlssg-to-xefg").unwrap();
        let xess = lookup("xess").unwrap();
        assert!(opti.is_optional() && dtx.is_optional());
        assert!(!bulk_packages_for(false).any(|p| p.id == "optiscaler" || p.id == "dlssg-to-xefg"));
        assert!(is_7z_archive(opti) && !is_7z_archive(dtx));
        assert!(bulk_packages_for(false).any(|p| p.id == "mfg"));
        assert!(!bulk_packages_for(true).any(|p| p.id == "mfg"));
        assert!(check_mfg_allowed("mfg", true).is_err());
        assert!(check_mfg_allowed("mfg", false).is_ok());
        assert!(check_mfg_allowed("optiscaler", true).is_ok());
        // OptiScaler-F5 is a download of its own, and is taken only when chosen.
        let f5 = lookup("optiscaler-f5").unwrap();
        assert!(f5.is_optional() && !is_7z_archive(f5) && f5.folder != opti.folder);
        assert!(!bulk_packages_for(true).any(|p| p.id == "optiscaler-f5"));
        for name in [crate::optiscaler_xefg::OPTI_DLL_NAME, crate::optiscaler_xefg::F5_FORWARDER] {
            assert!(f5.members.iter().any(|m| m.name == name), "{name}");
        }
        assert!(check_mfg_allowed("dlssg-to-xefg", true).is_ok());
        assert!(check_mfg_allowed("xess", true).is_ok());
        // The build in the title, the address and the hashes move together.
        let Source::Archive { url, pin } = &dtx.source else { panic!("dlssg-to-xefg is an archive") };
        assert!(dtx.title.ends_with("build-37") && url.ends_with("/build-37/dlssg-to-xefg-37.zip"));
        assert_eq!(*pin, Some("58e57ba6f5ed555abafce7f237eb562f3a48371ad4c786391931e78240bdbc04"));
        assert!(dtx.members.iter().any(|m| m.name == "dlssg_to_xefg_intel_is_better.dll" && m.sha256 == "b33753405d17fe92963ad09e829c07e47d9420da353def267921c20160f20064"));
        // Existing XeSS runtime pins match the exact DLLs required by OptiScaler + dlssg-to-xefg.
        assert!(xess.members.iter().any(|m| m.name == "libxess_fg.dll" && m.sha256 == "ec5e0c65e075570c6ede72618bb666d0be0c2e10b2ea9762c0fe8cb8e375ab27"));
        assert!(xess.members.iter().any(|m| m.name == "libxell.dll" && m.sha256 == "d2030dcd694fda8f2ec7e044b13e6db8f0b56d4ba9113a5efad334e3f3ded8c7"));
    }

    #[test]
    fn extract_7z_verifies_member_hash_and_rejects_missing_entries() {
        let temp = tempfile::tempdir().unwrap();
        let archive_path = temp.path().join("sample.7z");
        let mut writer = sevenz_rust2::ArchiveWriter::create(&archive_path).unwrap();
        writer
            .push_archive_entry(sevenz_rust2::ArchiveEntry::new_file("OptiScaler.dll"), Some(&b"abc"[..]))
            .unwrap();
        writer.finish().unwrap();

        const MEMBERS: [Member; 1] = [Member::new(
            "OptiScaler.dll",
            "OptiScaler.dll",
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        )];
        let package = Package {
            id: "opti-test",
            title: "Fixture",
            detail: "",
            folder: "optiscaler",
            source: Source::Archive { url: "https://example.invalid/sample.7z", pin: None },
            members: &MEMBERS,
        };
        let staged = extract(File::open(&archive_path).unwrap(), temp.path(), &package).unwrap();
        assert_eq!(staged.len(), 1);
        let out = temp.path().join("out");
        commit(&out, staged).unwrap();
        assert_eq!(fs::read(out.join("OptiScaler.dll")).unwrap().as_slice(), b"abc");

        // Wrong hash fails cleanly without leaving files.
        const BAD: [Member; 1] = [Member::new(
            "OptiScaler.dll",
            "OptiScaler.dll",
            "0000000000000000000000000000000000000000000000000000000000000000",
        )];
        let bad_pkg = Package { members: &BAD, ..package };
        assert!(extract(File::open(&archive_path).unwrap(), temp.path(), &bad_pkg).is_err());
    }

    #[test]
    fn anr_is_brought_by_the_player_and_never_downloaded() {
        let anr = lookup("anr").unwrap();
        assert!(anr.is_optional() && anr.by_hand().is_some());
        assert_eq!(anr.folder, "anr");
        assert!(!bulk_packages_for(false).any(|p| p.id == "anr"));
        assert!(!bulk_packages_for(true).any(|p| p.id == "anr"));
        let error = check_download_allowed(anr).unwrap_err().to_string();
        assert!(error.contains("does not download ANR") && error.contains("releases/tag/v0.2.0"), "{error}");
        assert!(PACKAGES.iter().filter(|p| p.id != "anr").all(|p| check_download_allowed(p).is_ok()));
    }

    #[test]
    fn anr_members_are_the_bin_folder_and_stay_inside_it() {
        let anr = lookup("anr").unwrap();
        assert_eq!(anr.members.len(), 53);
        assert!(anr.members.iter().any(|m| m.name == "anr.dll"));
        let mut names = std::collections::HashSet::new();
        for member in anr.members {
            assert!(names.insert(member.name.to_ascii_lowercase()), "{}", member.name);
            assert!(
                Path::new(member.name).components().all(|part| matches!(part, std::path::Component::Normal(_)))
                    && !member.name.contains(['\\', ':']),
                "{}",
                member.name
            );
            assert_eq!(member.in_archive, format!("anr-sdk-windows-x64-0.2.0/bin/{}", member.name));
            assert!(member.sha256.len() == 64 && member.sha256.bytes().all(|c| c.is_ascii_hexdigit()), "{}", member.name);
            assert!(!member.name.starts_with("D3D12/") && !member.optional);
        }
        let status = list(None).into_iter().find(|p| p.id == "anr").unwrap();
        assert!(status.by_hand && status.files == 53 && status.missing.len() == 53);
    }

    #[test]
    fn a_by_hand_zip_is_unpacked_with_its_nested_folders_or_not_at_all() {
        const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        const FILES: [Member; 2] = [
            Member::new("anr.dll", "sdk/bin/anr.dll", ABC),
            Member::new("programs/sr/pack.nrx", "sdk/bin/programs/sr/pack.nrx", ABC),
        ];
        let package = Package { id: "t", title: "Fixture", detail: "", folder: "anr", source: Source::ByHand { page: "" }, members: &FILES };
        let zip = |second: &str| {
            let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            for (name, text) in [("sdk/bin/anr.dll", "abc"), ("sdk/bin/programs/sr/pack.nrx", second), ("sdk/README.md", "other")] {
                writer.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
                writer.write_all(text.as_bytes()).unwrap();
            }
            writer.finish().unwrap()
        };
        let temp = tempfile::tempdir().unwrap();
        let (dir, _guard) = prepare_dir(temp.path(), &package).unwrap();
        // Another version: nothing is left behind.
        assert!(extract(zip("changed"), &dir, &package).is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        commit(&dir, extract(zip("abc"), &dir, &package).unwrap()).unwrap();
        assert!(status(temp.path(), &package).status == State::Verified);
    }

    /// With the real download: `ANR_ZIP=<zip> cargo test the_real_anr_zip -- --ignored`
    #[test]
    #[ignore = "needs the ANR SDK zip, which the repository does not carry"]
    fn the_real_anr_zip_imports_as_verified() {
        let zip = std::env::var_os("ANR_ZIP").expect("ANR_ZIP names the SDK zip");
        let anr = lookup("anr").unwrap();
        let temp = tempfile::tempdir().unwrap();
        let (dir, _guard) = prepare_dir(temp.path(), anr).unwrap();
        commit(&dir, extract(File::open(zip).unwrap(), &dir, anr).unwrap()).unwrap();
        let status = status(temp.path(), anr);
        assert!(status.status == State::Verified, "missing {:?}, differs {:?}", status.missing, status.mismatched);
        assert!(!dir.join("D3D12").exists());
        println!("{} files Verified", status.files);
    }
}
