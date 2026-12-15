use crate::RenderError;
use windows::core::PCSTR;
use windows::Win32::Graphics::Direct3D::Fxc::{
    D3DCompile, D3DCOMPILE_ENABLE_STRICTNESS, D3DCOMPILE_OPTIMIZATION_LEVEL3,
};
use windows::Win32::Graphics::Direct3D::ID3DBlob;

const COMPOSITOR_HLSL: &str = r#"
cbuffer DrawParams : register(b0) {
    float4 solid_color;
    float2 uv_scale;
    float2 uv_max;
};

struct VsOut {
    float4 pos : SV_POSITION;
    float2 uv  : TEXCOORD0;
};

VsOut vs_main(uint vid : SV_VertexID) {
    VsOut output;
    float2 tex = float2((vid << 1) & 2, vid & 2);
    output.pos = float4(tex * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
    output.uv = tex * uv_scale;
    return output;
}

Texture2D src_tex : register(t0);
SamplerState linear_clamp : register(s0);

float4 ps_textured(VsOut input) : SV_TARGET {
    float2 uv = clamp(input.uv, float2(0.0, 0.0), uv_max);
    float4 sample_color = src_tex.Sample(linear_clamp, uv);
    return float4(sample_color.rgb, 1.0);
}

float4 ps_solid(VsOut input) : SV_TARGET {
    return solid_color;
}
"#;

/// Compiled HLSL shader bytecode blobs for the stage compositor.
#[derive(Debug, Clone)]
pub struct CompiledShaders {
    pub vs_bytecode: Vec<u8>,
    pub ps_textured_bytecode: Vec<u8>,
    pub ps_solid_bytecode: Vec<u8>,
}

/// Compiles the embedded HLSL vertex and pixel shaders via `D3DCompile`.
pub fn compile_embedded_shaders() -> Result<CompiledShaders, RenderError> {
    let vs_bytecode = compile_stage(COMPOSITOR_HLSL, c"vs_main", c"vs_5_0")?;
    let ps_textured_bytecode = compile_stage(COMPOSITOR_HLSL, c"ps_textured", c"ps_5_0")?;
    let ps_solid_bytecode = compile_stage(COMPOSITOR_HLSL, c"ps_solid", c"ps_5_0")?;
    Ok(CompiledShaders {
        vs_bytecode,
        ps_textured_bytecode,
        ps_solid_bytecode,
    })
}

fn compile_stage(
    source: &str,
    entry: &std::ffi::CStr,
    target: &std::ffi::CStr,
) -> Result<Vec<u8>, RenderError> {
    let mut code_blob: Option<ID3DBlob> = None;
    let mut error_blob: Option<ID3DBlob> = None;
    let flags = D3DCOMPILE_ENABLE_STRICTNESS | D3DCOMPILE_OPTIMIZATION_LEVEL3;

    // SAFETY: `source`, `entry`, and `target` remain alive and null-terminated (for entry/target) for the call.
    let hr = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            PCSTR(c"sharestage_compositor.hlsl".as_ptr().cast()),
            None,
            None,
            PCSTR(entry.as_ptr().cast()),
            PCSTR(target.as_ptr().cast()),
            flags,
            0,
            &mut code_blob,
            Some(&mut error_blob),
        )
    };

    if let Err(err) = hr {
        let diag = error_blob
            .as_ref()
            .map(blob_to_lossy_string)
            .unwrap_or_default();
        return Err(RenderError::ShaderCompile(format!(
            "{} ({}): {err} {diag}",
            entry.to_string_lossy(),
            target.to_string_lossy()
        )));
    }

    let blob = code_blob.ok_or_else(|| {
        RenderError::ShaderCompile(format!(
            "{}: D3DCompile succeeded without bytecode blob",
            entry.to_string_lossy()
        ))
    })?;

    Ok(blob_to_bytes(&blob))
}

fn blob_to_bytes(blob: &ID3DBlob) -> Vec<u8> {
    // SAFETY: `GetBufferPointer` and `GetBufferSize` define a valid readable buffer owned by `blob`.
    unsafe {
        let ptr = blob.GetBufferPointer().cast::<u8>();
        let len = blob.GetBufferSize();
        if ptr.is_null() || len == 0 {
            Vec::new()
        } else {
            std::slice::from_raw_parts(ptr, len).to_vec()
        }
    }
}

fn blob_to_lossy_string(blob: &ID3DBlob) -> String {
    String::from_utf8_lossy(&blob_to_bytes(blob))
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hlsl_shaders_compile_cleanly() {
        let compiled = compile_embedded_shaders().expect("HLSL compile failed");
        assert!(!compiled.vs_bytecode.is_empty());
        assert!(!compiled.ps_textured_bytecode.is_empty());
        assert!(!compiled.ps_solid_bytecode.is_empty());
    }
}
