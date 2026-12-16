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
    float2 valid_size;
    float2 dst_size;
};

struct VsOut {
    float4 pos     : SV_POSITION;
    float2 uv      : TEXCOORD0;
    float2 norm_uv : TEXCOORD1;
};

VsOut vs_main(uint vid : SV_VertexID) {
    VsOut output;
    float2 tex = float2((vid << 1) & 2, vid & 2);
    output.pos = float4(tex * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
    output.uv = tex * uv_scale;
    output.norm_uv = tex;
    return output;
}

Texture2D src_tex : register(t0);
SamplerState linear_clamp : register(s0);

float4 ps_textured_point(VsOut input) : SV_TARGET {
    int2 max_coord = max(int2(valid_size) - int2(1, 1), int2(0, 0));
    int2 coord = clamp(int2(floor(input.norm_uv * valid_size)), int2(0, 0), max_coord);
    float4 sample_color = src_tex.Load(int3(coord, 0));
    return float4(sample_color.rgb, 1.0);
}

float4 catmull_rom_weights(float f) {
    float f2 = f * f;
    float f3 = f2 * f;
    return float4(
        -0.5 * f + f2 - 0.5 * f3,
        1.0 - 2.5 * f2 + 1.5 * f3,
        0.5 * f + 2.0 * f2 - 1.5 * f3,
        -0.5 * f2 + 0.5 * f3
    );
}

float4 ps_textured_bicubic(VsOut input) : SV_TARGET {
    int2 max_coord = max(int2(valid_size) - int2(1, 1), int2(0, 0));
    float2 src_pos = input.norm_uv * valid_size - 0.5;
    float2 fl = floor(src_pos);
    int2 base = int2(fl);
    float2 f = src_pos - fl;
    float4 wx = catmull_rom_weights(f.x);
    float4 wy = catmull_rom_weights(f.y);

    int x0 = clamp(base.x - 1, 0, max_coord.x);
    int x1 = clamp(base.x,     0, max_coord.x);
    int x2 = clamp(base.x + 1, 0, max_coord.x);
    int x3 = clamp(base.x + 2, 0, max_coord.x);

    int y0 = clamp(base.y - 1, 0, max_coord.y);
    int y1 = clamp(base.y,     0, max_coord.y);
    int y2 = clamp(base.y + 1, 0, max_coord.y);
    int y3 = clamp(base.y + 2, 0, max_coord.y);

    float3 r0 =
        src_tex.Load(int3(x0, y0, 0)).rgb * wx.x +
        src_tex.Load(int3(x1, y0, 0)).rgb * wx.y +
        src_tex.Load(int3(x2, y0, 0)).rgb * wx.z +
        src_tex.Load(int3(x3, y0, 0)).rgb * wx.w;
    float3 r1 =
        src_tex.Load(int3(x0, y1, 0)).rgb * wx.x +
        src_tex.Load(int3(x1, y1, 0)).rgb * wx.y +
        src_tex.Load(int3(x2, y1, 0)).rgb * wx.z +
        src_tex.Load(int3(x3, y1, 0)).rgb * wx.w;
    float3 r2 =
        src_tex.Load(int3(x0, y2, 0)).rgb * wx.x +
        src_tex.Load(int3(x1, y2, 0)).rgb * wx.y +
        src_tex.Load(int3(x2, y2, 0)).rgb * wx.z +
        src_tex.Load(int3(x3, y2, 0)).rgb * wx.w;
    float3 r3 =
        src_tex.Load(int3(x0, y3, 0)).rgb * wx.x +
        src_tex.Load(int3(x1, y3, 0)).rgb * wx.y +
        src_tex.Load(int3(x2, y3, 0)).rgb * wx.z +
        src_tex.Load(int3(x3, y3, 0)).rgb * wx.w;

    float3 color = saturate(r0 * wy.x + r1 * wy.y + r2 * wy.z + r3 * wy.w);
    return float4(color, 1.0);
}

float4 ps_textured_area(VsOut input) : SV_TARGET {
    float2 step_uv = uv_scale / max(dst_size, float2(1.0, 1.0));
    float3 acc = float3(0.0, 0.0, 0.0);
    [unroll]
    for (int iy = 0; iy < 4; ++iy) {
        float oy = ((float)iy - 1.5) * 0.25;
        [unroll]
        for (int ix = 0; ix < 4; ++ix) {
            float ox = ((float)ix - 1.5) * 0.25;
            float2 uv = clamp(input.uv + float2(ox, oy) * step_uv, float2(0.0, 0.0), uv_max);
            acc += src_tex.SampleLevel(linear_clamp, uv, 0.0).rgb;
        }
    }
    return float4(acc * (1.0 / 16.0), 1.0);
}

float4 ps_solid(VsOut input) : SV_TARGET {
    return solid_color;
}
"#;

/// Compiled HLSL shader bytecode blobs for the stage compositor.
#[derive(Debug, Clone)]
pub struct CompiledShaders {
    pub vs_bytecode: Vec<u8>,
    pub ps_textured_point_bytecode: Vec<u8>,
    pub ps_textured_bicubic_bytecode: Vec<u8>,
    pub ps_textured_area_bytecode: Vec<u8>,
    pub ps_solid_bytecode: Vec<u8>,
}

/// Compiles the embedded HLSL vertex and pixel shaders via `D3DCompile`.
pub fn compile_embedded_shaders() -> Result<CompiledShaders, RenderError> {
    let vs_bytecode = compile_stage(COMPOSITOR_HLSL, c"vs_main", c"vs_5_0")?;
    let ps_textured_point_bytecode =
        compile_stage(COMPOSITOR_HLSL, c"ps_textured_point", c"ps_5_0")?;
    let ps_textured_bicubic_bytecode =
        compile_stage(COMPOSITOR_HLSL, c"ps_textured_bicubic", c"ps_5_0")?;
    let ps_textured_area_bytecode = compile_stage(COMPOSITOR_HLSL, c"ps_textured_area", c"ps_5_0")?;
    let ps_solid_bytecode = compile_stage(COMPOSITOR_HLSL, c"ps_solid", c"ps_5_0")?;
    Ok(CompiledShaders {
        vs_bytecode,
        ps_textured_point_bytecode,
        ps_textured_bicubic_bytecode,
        ps_textured_area_bytecode,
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
        assert!(!compiled.ps_textured_point_bytecode.is_empty());
        assert!(!compiled.ps_textured_bicubic_bytecode.is_empty());
        assert!(!compiled.ps_textured_area_bytecode.is_empty());
        assert!(!compiled.ps_solid_bytecode.is_empty());
    }
}
