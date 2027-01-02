mod warp;
use serde_json::{json, Value};
use std::{env, fs, path::Path, ptr, slice};
use windows::{
    core::{s, Interface, GUID, HRESULT, HSTRING},
    Win32::{
        Graphics::{
            Direct3D::{Dxc::*, *},
            Direct3D12::*,
        },
        System::LibraryLoader::*,
    },
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

// Load both halves from the chosen SDK, without searching PATH or the working
// directory. These modules stay loaded for the lifetime of this one-pair process.
unsafe fn create<T: Interface>(dll: &Path, class: &GUID) -> Result<T> {
    type Factory =
        unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut std::ffi::c_void) -> HRESULT;
    let module = LoadLibraryExW(
        &HSTRING::from(dll),
        None,
        LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
    )?;
    let proc = GetProcAddress(module, s!("DxcCreateInstance")).ok_or("no DXC factory")?;
    let factory: Factory = std::mem::transmute(proc);
    let mut result = ptr::null_mut();
    factory(class, &T::IID, &mut result).ok()?;
    if result.is_null() {
        return Err("DXC returned no interface".into());
    }
    Ok(T::from_raw(result))
}

struct Sdk {
    utils: IDxcUtils,
    validator: IDxcValidator,
    compiler: IDxcCompiler,
}

struct Shader {
    bytes: Vec<u8>,
    bindings: Vec<D3D12_SHADER_INPUT_BIND_DESC>,
    info: Value,
}

unsafe fn text(blob: &IDxcBlobEncoding) -> String {
    let bytes = slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize());
    String::from_utf8_lossy(bytes).trim_matches('\0').to_owned()
}

fn class(ty: D3D_SHADER_INPUT_TYPE) -> &'static str {
    match ty {
        D3D_SIT_CBUFFER => "CBV",
        D3D_SIT_SAMPLER => "sampler",
        D3D_SIT_TEXTURE
        | D3D_SIT_STRUCTURED
        | D3D_SIT_BYTEADDRESS
        | D3D_SIT_TBUFFER
        | D3D_SIT_RTACCELERATIONSTRUCTURE => "SRV",
        _ => "UAV",
    }
}

impl Sdk {
    unsafe fn inspect(&self, path: &Path) -> Result<Shader> {
        let bytes = fs::read(path)?;
        let buf = DxcBuffer {
            Ptr: bytes.as_ptr().cast(),
            Size: bytes.len(),
            Encoding: 0,
        };
        let blob = self
            .utils
            .CreateBlobFromPinned(buf.Ptr, buf.Size.try_into()?, DXC_CP_ACP)?;
        let op = self
            .validator
            .Validate(&blob, 0)
            .map_err(|e| format!("DXIL validation failed: {e}"))?;
        if op.GetStatus()?.is_err() {
            return Err(format!("DXIL validation failed: {}", text(&op.GetErrorBuffer()?)).into());
        }
        let mut raw = ptr::null_mut();
        self.utils
            .CreateReflection(&buf, &ID3D12ShaderReflection::IID, &mut raw)?;
        if raw.is_null() {
            return Err("DXC returned no reflection".into());
        }
        let reflection = ID3D12ShaderReflection::from_raw(raw);
        let mut desc = D3D12_SHADER_DESC::default();
        reflection.GetDesc(&mut desc)?;
        let mut bindings = Vec::new();
        for i in 0..desc.BoundResources {
            let mut b = D3D12_SHADER_INPUT_BIND_DESC::default();
            reflection.GetResourceBindingDesc(i, &mut b)?;
            b.Name = Default::default(); // owned by reflection, not part of the ABI
            bindings.push(b);
        }
        bindings.sort_by_key(|b| (class(b.Type), b.Space, b.BindPoint));
        let layout: Vec<_> = bindings.iter().map(|b| json!({
            "class": class(b.Type), "slot": b.BindPoint, "space": b.Space, "count": b.BindCount,
            "type": b.Type.0, "dimension": b.Dimension.0, "return": b.ReturnType.0,
            "flags": b.uFlags, "samples": b.NumSamples
        })).collect();
        let signature = |input: bool, count| -> Result<Vec<Value>> {
            (0..count).map(|i| {
                let mut p = D3D12_SIGNATURE_PARAMETER_DESC::default();
                if input { reflection.GetInputParameterDesc(i, &mut p)?; }
                else { reflection.GetOutputParameterDesc(i, &mut p)?; }
                Ok(json!({"semantic":p.SemanticName.to_string()?, "index":p.SemanticIndex,
                    "register":p.Register, "system":p.SystemValueType.0, "component":p.ComponentType.0,
                    "mask":p.Mask, "stream":p.Stream, "precision":p.MinPrecision.0}))
            }).collect()
        };
        let stage = desc.Version >> 16;
        let (mut x, mut y, mut z) = (0, 0, 0);
        if stage == 5 {
            reflection.GetThreadGroupSize(Some(&mut x), Some(&mut y), Some(&mut z));
        }
        let asm = text(&self.compiler.Disassemble(&blob)?);
        // Stripped pack entries lack STAT. Count LLVM instructions in function
        // bodies consistently for both stripped and unstripped containers.
        let mut body = false;
        let (mut instructions, mut defs, mut barriers) = (0, 0, 0);
        for line in asm.lines() {
            if line.starts_with("define ") {
                body = true;
                continue;
            }
            if line.starts_with('}') {
                body = false;
            }
            if body && line.starts_with("  ") && !line.starts_with("   ") {
                let op = line.trim();
                if op.is_empty() || op.starts_with([';', ']']) {
                    continue;
                }
                instructions += 1;
                defs += i32::from(op.starts_with('%') && op.contains(" = "));
                barriers += i32::from(op.contains("call void @dx.op.barrier"));
            }
        }
        let heap_flags = D3D_SHADER_REQUIRES_RESOURCE_DESCRIPTOR_HEAP_INDEXING
            | D3D_SHADER_REQUIRES_SAMPLER_DESCRIPTOR_HEAP_INDEXING;
        let info = json!({
            "interface": {"stage":stage, "threads":[x,y,z], "bindings":layout,
                "direct_heap_flags":reflection.GetRequiresFlags() & u64::from(heap_flags),
                "inputs":signature(true,desc.InputParameters)?, "outputs":signature(false,desc.OutputParameters)?},
            "metrics":{"instructions":instructions, "temp_registers":desc.TempRegisterCount, "ssa_definitions":defs, "barriers":barriers}
        });
        Ok(Shader {
            bytes,
            bindings,
            info,
        })
    }
}

fn run() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if !(3..=4).contains(&args.len()) {
        return Err("expected SDK directory, two DXIL files and optional vertex shader".into());
    }
    let sdk = Path::new(&args[0]);
    unsafe {
        let compiler = sdk.join("dxcompiler.dll");
        let api = Sdk {
            utils: create(&compiler, &CLSID_DxcUtils)?,
            compiler: create(&compiler, &CLSID_DxcCompiler)?,
            validator: create(&sdk.join("dxil.dll"), &CLSID_DxcValidator)?,
        };
        let a = api
            .inspect(Path::new(&args[1]))
            .map_err(|e| format!("baseline: {e}"))?;
        let b = api
            .inspect(Path::new(&args[2]))
            .map_err(|e| format!("candidate: {e}"))?;
        let mut report = json!({"baseline":a.info,"candidate":b.info});
        if args.len() == 4 && a.info["interface"] == b.info["interface"] {
            match warp::compare(&a, &b, Path::new(&args[3])) {
                Ok(trials) => report["warp"] = trials,
                Err(e) => report["error"] = json!(e.to_string()),
            }
        }
        println!("{}", report);
    }
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
