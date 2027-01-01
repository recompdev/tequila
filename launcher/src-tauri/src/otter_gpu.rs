//! Preflight for an enabled OtterRR ASI only. Query the same physical adapter
//! as Hardware, including on laptops with two Vulkan devices.
use ash::{Entry, vk};
use windows::{
    Win32::{
        Foundation::{FreeLibrary, HMODULE, LUID},
        Graphics::{Direct3D::D3D_FEATURE_LEVEL_12_0, Direct3D12::*, Dxgi::IDXGIAdapter1},
        System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    },
    core::{Interface, s, w},
};

struct SystemModule(HMODULE);
impl Drop for SystemModule {
    fn drop(&mut self) {
        // SAFETY: owned LoadLibraryExW reference, released after all calls and devices.
        unsafe {
            let _ = FreeLibrary(self.0);
        }
    }
}

fn vulkan(luid: LUID) -> Option<bool> {
    let mut expected = [0; 8];
    expected[..4].copy_from_slice(&luid.LowPart.to_le_bytes());
    expected[4..].copy_from_slice(&luid.HighPart.to_le_bytes());
    // SAFETY: use the system loader only, resolve its exported Vulkan entry
    // point with the Vulkan ABI. The instance is destroyed before unloading.
    unsafe {
        let module = SystemModule(
            LoadLibraryExW(w!("vulkan-1.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?,
        );
        let proc = GetProcAddress(module.0, s!("vkGetInstanceProcAddr"))?;
        let entry = Entry::from_static_fn(ash::StaticFn {
            get_instance_proc_addr: std::mem::transmute(proc),
        });
        if entry.try_enumerate_instance_version().ok()?? < vk::API_VERSION_1_3 {
            return Some(false);
        }
        let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_3);
        let instance = entry
            .create_instance(
                &vk::InstanceCreateInfo::default().application_info(&app),
                None,
            )
            .ok()?;
        let found = instance.enumerate_physical_devices().is_ok_and(|devices| {
            devices.into_iter().any(|device| {
                let mut id = vk::PhysicalDeviceIDProperties::default();
                let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut id);
                instance.get_physical_device_properties2(device, &mut properties);
                if properties.properties.vendor_id != 0x1002
                    || properties.properties.api_version < vk::API_VERSION_1_3
                    || id.device_luid_valid == 0
                    || id.device_luid != expected
                {
                    return false;
                }
                if !instance
                    .enumerate_device_extension_properties(device)
                    .is_ok_and(|extensions| {
                        extensions.iter().any(|e| {
                            e.extension_name_as_c_str().ok()
                                == Some(vk::KHR_COOPERATIVE_MATRIX_NAME)
                        })
                    })
                {
                    return false;
                }
                let mut matrix = vk::PhysicalDeviceCooperativeMatrixFeaturesKHR::default();
                let mut features = vk::PhysicalDeviceFeatures2::default().push_next(&mut matrix);
                instance.get_physical_device_features2(device, &mut features);
                matrix.cooperative_matrix != 0
            })
        });
        instance.destroy_instance(None);
        Some(found)
    }
}

fn ray_tracing(adapter: &IDXGIAdapter1) -> Option<&'static str> {
    // SAFETY: same system D3D12CreateDevice entry point as pcinfo::upload_heaps.
    // Use the documented structures and sizes for the two read-only queries.
    unsafe {
        let module =
            SystemModule(LoadLibraryExW(w!("d3d12.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?);
        let create: PFN_D3D12_CREATE_DEVICE =
            std::mem::transmute(GetProcAddress(module.0, s!("D3D12CreateDevice"))?);
        let mut device: Option<ID3D12Device> = None;
        create?(
            std::mem::transmute_copy(adapter),
            D3D_FEATURE_LEVEL_12_0,
            &ID3D12Device::IID,
            &mut device as *mut _ as *mut _,
        )
        .ok()
        .ok()?;
        let device = device?;
        let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
        device
            .CheckFeatureSupport(
                D3D12_FEATURE_D3D12_OPTIONS5,
                (&raw mut options).cast(),
                size_of_val(&options) as u32,
            )
            .ok()?;
        if options.RaytracingTier.0 < D3D12_RAYTRACING_TIER_1_0.0 {
            return None;
        }
        let mut model = D3D12_FEATURE_DATA_SHADER_MODEL {
            HighestShaderModel: D3D_SHADER_MODEL_6_6,
        };
        let pt = options.RaytracingTier.0 >= D3D12_RAYTRACING_TIER_1_1.0
            && device
                .CheckFeatureSupport(
                    D3D12_FEATURE_SHADER_MODEL,
                    (&raw mut model).cast(),
                    size_of_val(&model) as u32,
                )
                .is_ok()
            && model.HighestShaderModel.0 >= D3D_SHADER_MODEL_6_6.0;
        Some(if pt { "pt" } else { "rr" })
    }
}

pub fn check() -> &'static str {
    let Some((adapter, desc)) = crate::hardware::preferred_adapter() else {
        return "unknown";
    };
    // AMD device IDs in OtterRR v2.1.3 gpu_arch.hpp. Unknown devices stay
    // unavailable until confirmed, even if another adapter supports Vulkan.
    if desc.VendorId != 0x1002
        || !matches!(desc.DeviceId,
        0x7550 | 0x7551 | 0x7590 | 0x7448..=0x744c | 0x745e | 0x7460 | 0x7461 |
        0x7470 | 0x747e | 0x73f0 | 0x7480 | 0x7481 | 0x7483 | 0x7487 | 0x7489 |
        0x748b | 0x7499 | 0x749f | 0x15bf | 0x15c8 | 0x1900..=0x1902 |
        0x150e | 0x1586 | 0x1114)
    {
        return "gpu";
    }
    if vulkan(desc.AdapterLuid) != Some(true) {
        return "vulkan";
    }
    ray_tracing(&adapter).unwrap_or("dxr")
}
