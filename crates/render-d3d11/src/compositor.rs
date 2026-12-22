use crate::shaders::compile_embedded_shaders;
use crate::{D3d11Context, RenderError};
use core_domain::{
    compute_aspect_fit, compute_crop_or_fit, compute_split_layout, RectF, SlotId, SplitRatio,
};
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D::{
    D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST, D3D11_SRV_DIMENSION_TEXTURE2D,
};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11BlendState, ID3D11Buffer, ID3D11Device, ID3D11PixelShader, ID3D11RasterizerState,
    ID3D11RenderTargetView, ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D,
    ID3D11VertexShader, D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_SHADER_RESOURCE, D3D11_BLEND_DESC,
    D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD, D3D11_BLEND_ZERO, D3D11_BUFFER_DESC,
    D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_COMPARISON_NEVER, D3D11_CPU_ACCESS_WRITE, D3D11_CULL_NONE,
    D3D11_FILL_SOLID, D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_MAPPED_SUBRESOURCE,
    D3D11_MAP_WRITE_DISCARD, D3D11_RASTERIZER_DESC, D3D11_RENDER_TARGET_BLEND_DESC,
    D3D11_SAMPLER_DESC, D3D11_SHADER_RESOURCE_VIEW_DESC, D3D11_SHADER_RESOURCE_VIEW_DESC_0,
    D3D11_SUBRESOURCE_DATA, D3D11_TEX2D_SRV, D3D11_TEXTURE2D_DESC, D3D11_TEXTURE_ADDRESS_CLAMP,
    D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC, D3D11_USAGE_IMMUTABLE, D3D11_VIEWPORT,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_TYPELESS, DXGI_FORMAT_B8G8R8A8_UNORM,
    DXGI_FORMAT_R8G8B8A8_TYPELESS, DXGI_FORMAT_R8G8B8A8_UNORM,
};

const SLATE_BG: [f32; 4] = [15.0 / 255.0, 23.0 / 255.0, 42.0 / 255.0, 1.0];
const PURE_BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
/// Midnight curtain: navy, a little lighter just above the middle and darker to the edges.
const MIDNIGHT_CENTER: [f32; 3] = [40.0, 58.0, 86.0];
const MIDNIGHT_EDGE: [f32; 3] = [16.0, 22.0, 33.0];
const MIDNIGHT_CLEAR: [f32; 4] = [16.0 / 255.0, 22.0 / 255.0, 33.0 / 255.0, 1.0];
/// Size of the gradient texture stretched over the screen (smooth when filtered up).
const MIDNIGHT_TEX: (u32, u32) = (480, 270);
const SLATE_CARD_COLOR: [f32; 4] = [30.0 / 255.0, 41.0 / 255.0, 59.0 / 255.0, 1.0];
const SLATE_ACCENT_COLOR: [f32; 4] = [51.0 / 255.0, 65.0 / 255.0, 85.0 / 255.0, 1.0];
const SPLIT_DIVIDER_COLOR: [f32; 4] = [30.0 / 255.0, 41.0 / 255.0, 59.0 / 255.0, 1.0];
const SPLIT_DIVIDER_PX: f32 = 2.0;

#[repr(C)]
#[derive(Clone, Copy)]
struct DrawParams {
    solid_color: [f32; 4],
    uv_scale: [f32; 2],
    uv_max: [f32; 2],
    valid_size: [f32; 2],
    dst_size: [f32; 2],
}

/// Background visual style used for `Standby` and `Curtain` modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurtainStyle {
    /// Midnight blue: a soft navy glow, calm on a projector and clearly "paused".
    Midnight,
    SlateText,
    PureBlack,
}

/// Content source and layout parameters for a single compositor pass.
pub enum RenderMode<'a> {
    Standby,
    Curtain,
    Single {
        tex: &'a ID3D11Texture2D,
        size: (u32, u32),
    },
    Split {
        left: (&'a ID3D11Texture2D, (u32, u32)),
        right: (&'a ID3D11Texture2D, (u32, u32)),
        ratio: SplitRatio,
    },
}

/// How a single (non-split) source is placed in its target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SingleFit {
    /// Letterbox or pillarbox the whole source, scaling it to fit.
    #[default]
    AspectFit,
    /// Like `AspectFit`, but a source only slightly larger than the target is shown 1:1 with
    /// its edges cropped (`core_domain::compute_crop_or_fit`), so text stays pixel-sharp.
    CropSlightOverflow,
}

/// Full rendering instruction passed to `StageCompositor::render_to_target`.
pub struct RenderPlan<'a> {
    pub mode: RenderMode<'a>,
    pub curtain_style: CurtainStyle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FreezeDescKey {
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    mip_levels: u32,
    array_size: u32,
    sample_count: u32,
    sample_quality: u32,
}

struct FreezeSlot {
    texture: ID3D11Texture2D,
    desc_key: FreezeDescKey,
    content_size: (u32, u32),
}

struct CurtainOverlay {
    texture: ID3D11Texture2D,
    size: (u32, u32),
}

/// Per-sink direct D3D11 compositor with independent per-slot GPU freeze textures.
pub struct StageCompositor {
    vs: ID3D11VertexShader,
    ps_textured_point: ID3D11PixelShader,
    ps_textured_bicubic: ID3D11PixelShader,
    ps_textured_area: ID3D11PixelShader,
    ps_solid: ID3D11PixelShader,
    cbuffer: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    rasterizer: ID3D11RasterizerState,
    blend_opaque: ID3D11BlendState,
    freeze_a: Option<FreezeSlot>,
    freeze_b: Option<FreezeSlot>,
    curtain_overlay: Option<CurtainOverlay>,
    midnight: Option<ID3D11Texture2D>,
}

/// RGBA pixels of the midnight curtain gradient, `w`×`h`, for a 16:9 screen. A light dither
/// keeps the dark gradient free of visible bands.
pub(crate) fn midnight_rgba(w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let fx = (x as f32 + 0.5) / w as f32 - 0.5;
            let fy = (y as f32 + 0.5) / h as f32 - 0.42;
            let d = ((fx * 16.0 / 9.0).powi(2) + fy.powi(2)).sqrt() / 0.85;
            let t = d.clamp(0.0, 1.0).powf(1.4);
            // Small ordered dither in [-0.5, 0.5).
            let bayer = [
                0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0,
                5.0,
            ];
            let dither = bayer[((y % 4) * 4 + (x % 4)) as usize] / 16.0 - 0.5;
            for c in 0..3 {
                let v = MIDNIGHT_CENTER[c] + (MIDNIGHT_EDGE[c] - MIDNIGHT_CENTER[c]) * t + dither;
                out.push(v.round().clamp(0.0, 255.0) as u8);
            }
            out.push(255);
        }
    }
    out
}

impl StageCompositor {
    /// Compiles embedded shaders and allocates D3D11 pipeline state objects on `ctx`.
    pub fn new(ctx: &D3d11Context) -> Result<Self, RenderError> {
        let compiled = compile_embedded_shaders()?;
        let device = ctx.device();

        let mut vs: Option<ID3D11VertexShader> = None;
        let mut ps_textured_point: Option<ID3D11PixelShader> = None;
        let mut ps_textured_bicubic: Option<ID3D11PixelShader> = None;
        let mut ps_textured_area: Option<ID3D11PixelShader> = None;
        let mut ps_solid: Option<ID3D11PixelShader> = None;
        // SAFETY: Bytecode slices come directly from successful `D3DCompile` invocations.
        unsafe {
            device
                .CreateVertexShader(&compiled.vs_bytecode, None, Some(&mut vs))
                .map_err(|e| RenderError::ResourceCreation(format!("CreateVertexShader: {e}")))?;
            device
                .CreatePixelShader(
                    &compiled.ps_textured_point_bytecode,
                    None,
                    Some(&mut ps_textured_point),
                )
                .map_err(|e| {
                    RenderError::ResourceCreation(format!("CreatePixelShader(point): {e}"))
                })?;
            device
                .CreatePixelShader(
                    &compiled.ps_textured_bicubic_bytecode,
                    None,
                    Some(&mut ps_textured_bicubic),
                )
                .map_err(|e| {
                    RenderError::ResourceCreation(format!("CreatePixelShader(bicubic): {e}"))
                })?;
            device
                .CreatePixelShader(
                    &compiled.ps_textured_area_bytecode,
                    None,
                    Some(&mut ps_textured_area),
                )
                .map_err(|e| {
                    RenderError::ResourceCreation(format!("CreatePixelShader(area): {e}"))
                })?;
            device
                .CreatePixelShader(&compiled.ps_solid_bytecode, None, Some(&mut ps_solid))
                .map_err(|e| {
                    RenderError::ResourceCreation(format!("CreatePixelShader(solid): {e}"))
                })?;
        }

        let cb_desc = D3D11_BUFFER_DESC {
            ByteWidth: std::mem::size_of::<DrawParams>() as u32,
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            MiscFlags: 0,
            StructureByteStride: 0,
        };
        let mut cbuffer: Option<ID3D11Buffer> = None;
        // SAFETY: `cb_desc.ByteWidth` (48 bytes) is a multiple of 16 as required by D3D11 constant buffers.
        unsafe {
            device
                .CreateBuffer(&cb_desc, None, Some(&mut cbuffer))
                .map_err(|e| RenderError::ResourceCreation(format!("CreateBuffer(cb): {e}")))?;
        }

        let sampler_desc = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            MipLODBias: 0.0,
            MaxAnisotropy: 1,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            BorderColor: [0.0; 4],
            MinLOD: 0.0,
            MaxLOD: f32::MAX,
        };
        let mut sampler: Option<ID3D11SamplerState> = None;
        unsafe {
            device
                .CreateSamplerState(&sampler_desc, Some(&mut sampler))
                .map_err(|e| RenderError::ResourceCreation(format!("CreateSamplerState: {e}")))?;
        }

        let rast_desc = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            CullMode: D3D11_CULL_NONE,
            FrontCounterClockwise: false.into(),
            DepthBias: 0,
            DepthBiasClamp: 0.0,
            SlopeScaledDepthBias: 0.0,
            DepthClipEnable: true.into(),
            ScissorEnable: false.into(),
            MultisampleEnable: false.into(),
            AntialiasedLineEnable: false.into(),
        };
        let mut rasterizer: Option<ID3D11RasterizerState> = None;
        unsafe {
            device
                .CreateRasterizerState(&rast_desc, Some(&mut rasterizer))
                .map_err(|e| {
                    RenderError::ResourceCreation(format!("CreateRasterizerState: {e}"))
                })?;
        }

        let rt_blend = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: false.into(),
            SrcBlend: D3D11_BLEND_ONE,
            DestBlend: D3D11_BLEND_ZERO,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_ONE,
            DestBlendAlpha: D3D11_BLEND_ZERO,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };
        let blend_desc = D3D11_BLEND_DESC {
            AlphaToCoverageEnable: false.into(),
            IndependentBlendEnable: false.into(),
            RenderTarget: [rt_blend; 8],
        };
        let mut blend_opaque: Option<ID3D11BlendState> = None;
        unsafe {
            device
                .CreateBlendState(&blend_desc, Some(&mut blend_opaque))
                .map_err(|e| RenderError::ResourceCreation(format!("CreateBlendState: {e}")))?;
        }

        Ok(Self {
            vs: vs.ok_or_else(|| RenderError::ResourceCreation("missing VS".into()))?,
            ps_textured_point: ps_textured_point
                .ok_or_else(|| RenderError::ResourceCreation("missing PS point".into()))?,
            ps_textured_bicubic: ps_textured_bicubic
                .ok_or_else(|| RenderError::ResourceCreation("missing PS bicubic".into()))?,
            ps_textured_area: ps_textured_area
                .ok_or_else(|| RenderError::ResourceCreation("missing PS area".into()))?,
            ps_solid: ps_solid
                .ok_or_else(|| RenderError::ResourceCreation("missing PS solid".into()))?,
            cbuffer: cbuffer
                .ok_or_else(|| RenderError::ResourceCreation("missing cbuffer".into()))?,
            sampler: sampler
                .ok_or_else(|| RenderError::ResourceCreation("missing sampler".into()))?,
            rasterizer: rasterizer
                .ok_or_else(|| RenderError::ResourceCreation("missing rasterizer".into()))?,
            blend_opaque: blend_opaque
                .ok_or_else(|| RenderError::ResourceCreation("missing blend state".into()))?,
            freeze_a: None,
            freeze_b: None,
            curtain_overlay: None,
            midnight: Some(create_rgba_texture(
                ctx,
                MIDNIGHT_TEX.0,
                MIDNIGHT_TEX.1,
                &midnight_rgba(MIDNIGHT_TEX.0, MIDNIGHT_TEX.1),
                "midnight",
            )?),
        })
    }

    /// Uploads (or clears when empty) an RGBA banner texture drawn centered in `CurtainStyle::SlateText` mode.
    pub fn set_curtain_overlay_rgba(
        &mut self,
        ctx: &D3d11Context,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        if width == 0 || height == 0 || rgba.is_empty() {
            self.curtain_overlay = None;
            return Ok(());
        }
        let expected_len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| {
                RenderError::ResourceCreation("curtain overlay dimensions overflow".into())
            })?;
        if rgba.len() != expected_len {
            return Err(RenderError::ResourceCreation(format!(
                "curtain overlay RGBA byte length {} != expected {}",
                rgba.len(),
                expected_len
            )));
        }

        let texture = create_rgba_texture(ctx, width, height, rgba, "curtain")?;
        self.curtain_overlay = Some(CurtainOverlay {
            texture,
            size: (width, height),
        });
        Ok(())
    }

    /// Copies `src` into the GPU freeze texture for `slot`, recreating it if dimensions or format changed.
    pub fn snapshot_slot_freeze(
        &mut self,
        ctx: &D3d11Context,
        slot: SlotId,
        src: &ID3D11Texture2D,
        size: (u32, u32),
    ) -> Result<(), RenderError> {
        if size.0 == 0 || size.1 == 0 {
            return Err(RenderError::ResourceCreation(
                "freeze snapshot content size must be non-zero".to_string(),
            ));
        }

        let mut src_desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: `src` is a valid `ID3D11Texture2D`.
        unsafe { src.GetDesc(&mut src_desc) };
        if src_desc.Width == 0 || src_desc.Height == 0 || src_desc.SampleDesc.Count != 1 {
            return Err(RenderError::ResourceCreation(format!(
                "unsupported source texture desc for freeze ({}x{}, samples={})",
                src_desc.Width, src_desc.Height, src_desc.SampleDesc.Count
            )));
        }

        let key = FreezeDescKey {
            width: src_desc.Width,
            height: src_desc.Height,
            format: src_desc.Format,
            mip_levels: src_desc.MipLevels,
            array_size: src_desc.ArraySize,
            sample_count: src_desc.SampleDesc.Count,
            sample_quality: src_desc.SampleDesc.Quality,
        };
        let content_size = (size.0.min(src_desc.Width), size.1.min(src_desc.Height));

        let slot_ref = match slot {
            SlotId::A => &mut self.freeze_a,
            SlotId::B => &mut self.freeze_b,
        };

        if let Some(existing) = slot_ref.as_mut() {
            if existing.desc_key == key {
                if existing.texture.as_raw() != src.as_raw() {
                    // SAFETY: Both textures share identical dimensions, format, mip count, array size, and sample desc.
                    unsafe { ctx.context().CopyResource(&existing.texture, src) };
                }
                existing.content_size = content_size;
                return Ok(());
            }
        }

        let dst_desc = D3D11_TEXTURE2D_DESC {
            Width: src_desc.Width,
            Height: src_desc.Height,
            MipLevels: src_desc.MipLevels,
            ArraySize: src_desc.ArraySize,
            Format: src_desc.Format,
            SampleDesc: src_desc.SampleDesc,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut freeze_tex: Option<ID3D11Texture2D> = None;
        // SAFETY: `dst_desc` mirrors `src_desc` for an exact `CopyResource` match with SRV binding.
        unsafe {
            ctx.device()
                .CreateTexture2D(&dst_desc, None, Some(&mut freeze_tex))
                .map_err(|e| map_d3d_resource_err(ctx, format!("CreateTexture2D(freeze): {e}")))?;
        }
        let freeze_tex = freeze_tex
            .ok_or_else(|| RenderError::ResourceCreation("missing freeze texture".into()))?;
        // SAFETY: `freeze_tex` is a freshly created distinct resource with matching desc.
        unsafe { ctx.context().CopyResource(&freeze_tex, src) };

        *slot_ref = Some(FreezeSlot {
            texture: freeze_tex,
            desc_key: key,
            content_size,
        });
        Ok(())
    }

    /// Returns the frozen GPU texture and its content dimensions for `slot`, if any.
    pub fn freeze_texture(&self, slot: SlotId) -> Option<(&ID3D11Texture2D, (u32, u32))> {
        let entry = match slot {
            SlotId::A => self.freeze_a.as_ref(),
            SlotId::B => self.freeze_b.as_ref(),
        };
        entry.map(|f| (&f.texture, f.content_size))
    }

    /// Moves Slot B's freeze texture into Slot A (used when Slot A closes while Slot B is `SoftFrozen`).
    pub fn promote_freeze_b_to_a(&mut self) {
        self.freeze_a = self.freeze_b.take();
    }

    /// Releases both Slot A and Slot B freeze textures.
    pub fn clear_freeze(&mut self) {
        self.freeze_a = None;
        self.freeze_b = None;
    }

    /// Renders `plan` directly onto `rtv` at native target size `dst_w` x `dst_h`.
    pub fn render_to_target(
        &self,
        ctx: &D3d11Context,
        rtv: &ID3D11RenderTargetView,
        dst_w: u32,
        dst_h: u32,
        plan: &RenderPlan<'_>,
    ) -> Result<(), RenderError> {
        self.render_to_target_with_fit(ctx, rtv, dst_w, dst_h, plan, SingleFit::AspectFit)
    }

    /// `render_to_target`, with `fit` choosing how a single source is placed.
    pub fn render_to_target_with_fit(
        &self,
        ctx: &D3d11Context,
        rtv: &ID3D11RenderTargetView,
        dst_w: u32,
        dst_h: u32,
        plan: &RenderPlan<'_>,
        fit: SingleFit,
    ) -> Result<(), RenderError> {
        if dst_w == 0 || dst_h == 0 {
            return Ok(());
        }

        let clear = match plan.curtain_style {
            CurtainStyle::Midnight => MIDNIGHT_CLEAR,
            CurtainStyle::SlateText => SLATE_BG,
            CurtainStyle::PureBlack => PURE_BLACK,
        };

        let context = ctx.context();
        // SAFETY: All pipeline objects belong to `ctx.device()` and are bound on the Main Thread.
        unsafe {
            context.PSSetShaderResources(0, Some(&[None]));
            context.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
            context.ClearRenderTargetView(rtv, &clear);
            context.IASetInputLayout(None);
            context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            context.VSSetShader(&self.vs, None);
            context.VSSetConstantBuffers(0, Some(&[Some(self.cbuffer.clone())]));
            context.PSSetConstantBuffers(0, Some(&[Some(self.cbuffer.clone())]));
            context.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            context.RSSetState(&self.rasterizer);
            context.OMSetBlendState(&self.blend_opaque, None, u32::MAX);
            context.OMSetDepthStencilState(None, 0);
        }

        let result = self.render_mode_passes(ctx, dst_w, dst_h, plan, fit);

        // Unbind SRV slot 0 and RTV immediately to prevent WGC/staging/present resource hazards.
        // SAFETY: Clearing resource bindings with `None` is always valid on `ID3D11DeviceContext`.
        unsafe {
            context.PSSetShaderResources(0, Some(&[None]));
            context.OMSetRenderTargets(None, None);
        }

        result
    }

    fn render_mode_passes(
        &self,
        ctx: &D3d11Context,
        dst_w: u32,
        dst_h: u32,
        plan: &RenderPlan<'_>,
        single_fit: SingleFit,
    ) -> Result<(), RenderError> {
        match plan.mode {
            RenderMode::Standby | RenderMode::Curtain => {
                if plan.curtain_style == CurtainStyle::Midnight {
                    if let Some(bg) = &self.midnight {
                        let full = RectF {
                            x: 0.0,
                            y: 0.0,
                            width: dst_w as f32,
                            height: dst_h as f32,
                        };
                        self.draw_textured(ctx, bg, MIDNIGHT_TEX, full, (dst_w, dst_h))?;
                    }
                }
                if plan.curtain_style == CurtainStyle::SlateText && dst_w >= 8 && dst_h >= 8 {
                    if let Some(overlay) = &self.curtain_overlay {
                        let box_w = (dst_w as f32 * 0.75).clamp(1.0, dst_w as f32);
                        let box_h = (dst_h as f32 * 0.45).clamp(1.0, dst_h as f32);
                        let dst_box = RectF {
                            x: (dst_w as f32 - box_w) * 0.5,
                            y: (dst_h as f32 - box_h) * 0.5,
                            width: box_w,
                            height: box_h,
                        };
                        let fit = compute_aspect_fit(overlay.size.0, overlay.size.1, dst_box);
                        self.draw_textured(
                            ctx,
                            &overlay.texture,
                            overlay.size,
                            fit,
                            (dst_w, dst_h),
                        )?;
                    } else {
                        self.draw_slate_indicator(ctx, dst_w, dst_h)?;
                    }
                }
            }
            RenderMode::Single { tex, size } => {
                let dst = RectF {
                    x: 0.0,
                    y: 0.0,
                    width: dst_w as f32,
                    height: dst_h as f32,
                };
                let fit = match single_fit {
                    SingleFit::AspectFit => compute_aspect_fit(size.0, size.1, dst),
                    SingleFit::CropSlightOverflow => compute_crop_or_fit(size.0, size.1, dst),
                };
                self.draw_textured(ctx, tex, size, fit, (dst_w, dst_h))?;
            }
            RenderMode::Split { left, right, ratio } => {
                let split = compute_split_layout(dst_w, dst_h, ratio, SPLIT_DIVIDER_PX);
                let left_fit = compute_aspect_fit(left.1 .0, left.1 .1, split.left);
                self.draw_textured(ctx, left.0, left.1, left_fit, (dst_w, dst_h))?;
                self.draw_solid(ctx, split.divider, SPLIT_DIVIDER_COLOR)?;
                let right_fit = compute_aspect_fit(right.1 .0, right.1 .1, split.right);
                self.draw_textured(ctx, right.0, right.1, right_fit, (dst_w, dst_h))?;
            }
        }
        Ok(())
    }

    fn draw_slate_indicator(
        &self,
        ctx: &D3d11Context,
        dst_w: u32,
        dst_h: u32,
    ) -> Result<(), RenderError> {
        let fw = dst_w as f32;
        let fh = dst_h as f32;
        let max_card_w = (fw * 0.6).max(2.0);
        let card_w = (fw * 0.24).round().clamp(2.0, max_card_w).min(fw);
        let max_card_h = fh.clamp(2.0, 14.0);
        let card_h = (fh * 0.06).round().clamp(2.0, max_card_h).min(fh);
        let card_rect = RectF {
            x: ((fw - card_w) * 0.5).floor(),
            y: ((fh - card_h) * 0.5).floor(),
            width: card_w,
            height: card_h,
        };
        self.draw_solid(ctx, card_rect, SLATE_CARD_COLOR)?;

        let accent_w = (card_w * 0.45).round().max(1.0).min(card_w);
        let accent_h = (card_h * 0.35).round().max(1.0).min(card_h);
        let accent_rect = RectF {
            x: ((fw - accent_w) * 0.5).floor(),
            y: ((fh - accent_h) * 0.5).floor(),
            width: accent_w,
            height: accent_h,
        };
        self.draw_solid(ctx, accent_rect, SLATE_ACCENT_COLOR)
    }

    fn draw_textured(
        &self,
        ctx: &D3d11Context,
        tex: &ID3D11Texture2D,
        size: (u32, u32),
        dst_rect: RectF,
        target_bounds: (u32, u32),
    ) -> Result<(), RenderError> {
        if !is_drawable_rect(dst_rect)
            || size.0 == 0
            || size.1 == 0
            || target_bounds.0 == 0
            || target_bounds.1 == 0
        {
            return Ok(());
        }

        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: `tex` is a valid `ID3D11Texture2D`.
        unsafe { tex.GetDesc(&mut desc) };
        if desc.Width == 0 || desc.Height == 0 {
            return Ok(());
        }
        if (desc.BindFlags & D3D11_BIND_SHADER_RESOURCE.0 as u32) == 0 {
            return Err(RenderError::ResourceCreation(
                "source texture lacks D3D11_BIND_SHADER_RESOURCE".to_string(),
            ));
        }

        // Clamp sampling strictly within valid `ContentSize` so WGC window-shrink transition
        // textures never expose stale padding texels, even under bicubic/area resampling.
        let valid_w = size.0.min(desc.Width);
        let valid_h = size.1.min(desc.Height);
        if valid_w == 0 || valid_h == 0 {
            return Ok(());
        }
        let snapped = snap_rect_to_pixels(dst_rect, target_bounds.0, target_bounds.1);
        let dst_w_px = snapped.width as u32;
        let dst_h_px = snapped.height as u32;

        let tex_w = desc.Width as f32;
        let tex_h = desc.Height as f32;
        let uv_scale = [valid_w as f32 / tex_w, valid_h as f32 / tex_h];
        let uv_max = [
            ((valid_w as f32) - 0.5).max(0.0) / tex_w,
            ((valid_h as f32) - 0.5).max(0.0) / tex_h,
        ];

        let srv = create_srv_for_texture(ctx.device(), tex, &desc)
            .map_err(|e| map_d3d_resource_err(ctx, e))?;

        self.update_cbuffer(
            ctx,
            DrawParams {
                solid_color: [1.0; 4],
                uv_scale,
                uv_max,
                valid_size: [valid_w as f32, valid_h as f32],
                dst_size: [snapped.width, snapped.height],
            },
        )?;

        let ps = if dst_w_px == valid_w && dst_h_px == valid_h {
            &self.ps_textured_point
        } else if dst_w_px.saturating_mul(2) < valid_w || dst_h_px.saturating_mul(2) < valid_h {
            &self.ps_textured_area
        } else {
            &self.ps_textured_bicubic
        };

        let vp = viewport_from_rect(snapped);
        let context = ctx.context();
        // SAFETY: `srv` is valid for `tex`; SRV slot 0 is unbound immediately after `Draw`.
        unsafe {
            context.RSSetViewports(Some(&[vp]));
            context.PSSetShader(ps, None);
            context.PSSetShaderResources(0, Some(&[Some(srv)]));
            context.Draw(3, 0);
            context.PSSetShaderResources(0, Some(&[None]));
        }
        Ok(())
    }

    fn draw_solid(
        &self,
        ctx: &D3d11Context,
        dst_rect: RectF,
        color: [f32; 4],
    ) -> Result<(), RenderError> {
        if !is_drawable_rect(dst_rect) {
            return Ok(());
        }

        self.update_cbuffer(
            ctx,
            DrawParams {
                solid_color: color,
                uv_scale: [1.0, 1.0],
                uv_max: [1.0, 1.0],
                valid_size: [1.0, 1.0],
                dst_size: [dst_rect.width, dst_rect.height],
            },
        )?;

        let vp = viewport_from_rect(dst_rect);
        let context = ctx.context();
        // SAFETY: `ps_solid` reads only `cbuffer` and draws a single fullscreen triangle into `vp`.
        unsafe {
            context.RSSetViewports(Some(&[vp]));
            context.PSSetShader(&self.ps_solid, None);
            context.Draw(3, 0);
        }
        Ok(())
    }

    fn update_cbuffer(&self, ctx: &D3d11Context, params: DrawParams) -> Result<(), RenderError> {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: `cbuffer` is `D3D11_USAGE_DYNAMIC` with `D3D11_CPU_ACCESS_WRITE`.
        unsafe {
            ctx.context()
                .Map(
                    &self.cbuffer,
                    0,
                    D3D11_MAP_WRITE_DISCARD,
                    0,
                    Some(&mut mapped),
                )
                .map_err(|e| map_d3d_resource_err(ctx, format!("Map(cbuffer): {e}")))?;
            if mapped.pData.is_null() {
                ctx.context().Unmap(&self.cbuffer, 0);
                return Err(RenderError::ResourceCreation(
                    "Map(cbuffer) returned null pointer".to_string(),
                ));
            }
            *mapped.pData.cast::<DrawParams>() = params;
            ctx.context().Unmap(&self.cbuffer, 0);
        }
        Ok(())
    }
}

fn is_drawable_rect(rect: RectF) -> bool {
    rect.x.is_finite()
        && rect.y.is_finite()
        && rect.width.is_finite()
        && rect.height.is_finite()
        && rect.width > 0.0
        && rect.height > 0.0
}

/// Rounds `rect` to whole pixels inside the bounds. An axis wider than the bounds (a
/// deliberately cropped 1:1 source) keeps its size and offset, and the rasterizer clips it.
fn snap_rect_to_pixels(rect: RectF, bounds_w: u32, bounds_h: u32) -> RectF {
    fn snap_axis(pos: f32, len: f32, bound: f32) -> (f32, f32) {
        let len = len.round().max(1.0);
        if len > bound {
            return (pos.round(), len);
        }
        (pos.round().clamp(0.0, (bound - len).max(0.0)), len)
    }
    let (x, w) = snap_axis(rect.x, rect.width, bounds_w as f32);
    let (y, h) = snap_axis(rect.y, rect.height, bounds_h as f32);
    RectF {
        x,
        y,
        width: w,
        height: h,
    }
}

fn viewport_from_rect(rect: RectF) -> D3D11_VIEWPORT {
    D3D11_VIEWPORT {
        TopLeftX: rect.x,
        TopLeftY: rect.y,
        Width: rect.width,
        Height: rect.height,
        MinDepth: 0.0,
        MaxDepth: 1.0,
    }
}

fn create_srv_for_texture(
    device: &ID3D11Device,
    tex: &ID3D11Texture2D,
    desc: &D3D11_TEXTURE2D_DESC,
) -> Result<ID3D11ShaderResourceView, String> {
    let concrete_fmt = match desc.Format {
        DXGI_FORMAT_B8G8R8A8_TYPELESS => Some(DXGI_FORMAT_B8G8R8A8_UNORM),
        DXGI_FORMAT_R8G8B8A8_TYPELESS => Some(DXGI_FORMAT_R8G8B8A8_UNORM),
        _ => None,
    };

    let srv_desc = concrete_fmt.map(|format| D3D11_SHADER_RESOURCE_VIEW_DESC {
        Format: format,
        ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2D,
        Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D11_TEX2D_SRV {
                MostDetailedMip: 0,
                MipLevels: desc.MipLevels,
            },
        },
    });

    let mut srv: Option<ID3D11ShaderResourceView> = None;
    // SAFETY: `tex` has `D3D11_BIND_SHADER_RESOURCE` and `srv_desc` matches `desc.MipLevels`.
    unsafe {
        device
            .CreateShaderResourceView(
                tex,
                srv_desc.as_ref().map(|d| d as *const _),
                Some(&mut srv),
            )
            .map_err(|e| format!("CreateShaderResourceView: {e}"))?;
    }
    srv.ok_or_else(|| "missing shader resource view".to_string())
}

fn map_d3d_resource_err(ctx: &D3d11Context, msg: String) -> RenderError {
    if ctx.is_device_removed() {
        RenderError::DeviceRemoved
    } else {
        RenderError::ResourceCreation(msg)
    }
}

#[cfg(all(test, feature = "win-integration"))]
mod tests {
    use super::*;
    use capture_wgc::CapturedFrame;
    use windows::Win32::Graphics::Direct3D11::{
        ID3D11InfoQueue, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE,
        D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_DEBUG, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ,
        D3D11_MESSAGE, D3D11_MESSAGE_SEVERITY_CORRUPTION, D3D11_MESSAGE_SEVERITY_ERROR,
        D3D11_MESSAGE_SEVERITY_WARNING, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC,
        D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING,
    };
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};

    fn create_bgra_source_texture(
        ctx: &D3d11Context,
        w: u32,
        h: u32,
        fill_fn: impl Fn(u32, u32) -> [u8; 4],
    ) -> ID3D11Texture2D {
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                pixels.extend_from_slice(&fill_fn(x, y));
            }
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let init = D3D11_SUBRESOURCE_DATA {
            pSysMem: pixels.as_ptr().cast(),
            SysMemPitch: w * 4,
            SysMemSlicePitch: 0,
        };
        let mut tex: Option<ID3D11Texture2D> = None;
        unsafe {
            ctx.device()
                .CreateTexture2D(&desc, Some(&init), Some(&mut tex))
                .expect("CreateTexture2D source failed");
        }
        tex.expect("source texture missing")
    }

    fn create_target_rtv(
        ctx: &D3d11Context,
        w: u32,
        h: u32,
    ) -> (ID3D11Texture2D, ID3D11RenderTargetView) {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut tex: Option<ID3D11Texture2D> = None;
        unsafe {
            ctx.device()
                .CreateTexture2D(&desc, None, Some(&mut tex))
                .expect("CreateTexture2D target failed");
        }
        let tex = tex.expect("target texture missing");
        let mut rtv: Option<ID3D11RenderTargetView> = None;
        unsafe {
            ctx.device()
                .CreateRenderTargetView(&tex, None, Some(&mut rtv))
                .expect("CreateRenderTargetView failed");
        }
        (tex, rtv.expect("rtv missing"))
    }

    fn readback_bgra(ctx: &D3d11Context, tex: &ID3D11Texture2D, w: u32, h: u32) -> Vec<[u8; 4]> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut staging: Option<ID3D11Texture2D> = None;
        unsafe {
            ctx.device()
                .CreateTexture2D(&desc, None, Some(&mut staging))
                .expect("CreateTexture2D staging failed");
        }
        let staging = staging.expect("staging missing");
        unsafe {
            ctx.context().CopyResource(&staging, tex);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.context()
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .expect("Map staging failed");
            let pitch = mapped.RowPitch as usize;
            let base = mapped.pData.cast::<u8>();
            let mut out = Vec::with_capacity((w * h) as usize);
            for y in 0..h as usize {
                let row = std::slice::from_raw_parts(base.add(y * pitch), (w * 4) as usize);
                out.extend_from_slice(row.as_chunks::<4>().0);
            }
            ctx.context().Unmap(&staging, 0);
            out
        }
    }

    fn assert_no_d3d11_debug_warnings(ctx: &D3d11Context) {
        if (unsafe { ctx.device().GetCreationFlags() } & D3D11_CREATE_DEVICE_DEBUG.0) == 0 {
            return;
        }
        let Ok(queue) = ctx.device().cast::<ID3D11InfoQueue>() else {
            return;
        };
        unsafe {
            let count = queue.GetNumStoredMessagesAllowedByRetrievalFilter();
            let mut bad_messages = Vec::new();
            for idx in 0..count {
                let mut len = 0usize;
                if queue.GetMessage(idx, None, &mut len).is_ok() && len > 0 {
                    let mut buf = vec![0u64; len.div_ceil(8)];
                    let msg_ptr = buf.as_mut_ptr().cast::<D3D11_MESSAGE>();
                    if queue.GetMessage(idx, Some(msg_ptr), &mut len).is_ok() {
                        let msg = &*msg_ptr;
                        if matches!(
                            msg.Severity,
                            D3D11_MESSAGE_SEVERITY_CORRUPTION
                                | D3D11_MESSAGE_SEVERITY_ERROR
                                | D3D11_MESSAGE_SEVERITY_WARNING
                        ) {
                            let desc =
                                if !msg.pDescription.is_null() && msg.DescriptionByteLength > 0 {
                                    let slice = std::slice::from_raw_parts(
                                        msg.pDescription,
                                        msg.DescriptionByteLength.saturating_sub(1),
                                    );
                                    String::from_utf8_lossy(slice).into_owned()
                                } else {
                                    format!("D3D11 message id {:?}", msg.ID)
                                };
                            bad_messages.push(desc);
                        }
                    }
                }
            }
            assert!(
                bad_messages.is_empty(),
                "D3D11 debug layer reported warnings/errors: {bad_messages:?}"
            );
        }
    }

    #[test]
    fn compositor_renders_curtains_single_split_shrink_and_freezes() {
        let ctx = D3d11Context::new(true).expect("D3d11Context::new(true) should succeed");
        assert!(!ctx.is_device_removed());

        let mut comp = StageCompositor::new(&ctx).expect("StageCompositor::new should succeed");
        let (rt_tex, rtv) = create_target_rtv(&ctx, 160, 90);

        // 1. Curtain PureBlack vs SlateText
        comp.render_to_target(
            &ctx,
            &rtv,
            160,
            90,
            &RenderPlan {
                mode: RenderMode::Curtain,
                curtain_style: CurtainStyle::PureBlack,
            },
        )
        .expect("Curtain PureBlack render failed");
        let black_px = readback_bgra(&ctx, &rt_tex, 160, 90);
        assert_eq!(black_px[0], [0, 0, 0, 255]);
        assert_eq!(black_px[45 * 160 + 80], [0, 0, 0, 255]);

        comp.render_to_target(
            &ctx,
            &rtv,
            160,
            90,
            &RenderPlan {
                mode: RenderMode::Curtain,
                curtain_style: CurtainStyle::SlateText,
            },
        )
        .expect("Curtain SlateText render failed");
        let slate_px = readback_bgra(&ctx, &rt_tex, 160, 90);
        // Corner must match #0F172A -> BGRA [42, 23, 15, 255]; center has subtle indicator.
        assert_eq!(slate_px[0], [42, 23, 15, 255]);
        assert_ne!(slate_px[45 * 160 + 80], [42, 23, 15, 255]);

        // Custom RGBA curtain overlay renders centered in SlateText mode and stays hidden in PureBlack.
        let mut banner = Vec::with_capacity(64 * 16 * 4);
        for _ in 0..(64 * 16) {
            banner.extend_from_slice(&[240, 245, 250, 255]);
        }
        comp.set_curtain_overlay_rgba(&ctx, 64, 16, &banner)
            .expect("set_curtain_overlay_rgba should succeed");
        comp.render_to_target(
            &ctx,
            &rtv,
            160,
            90,
            &RenderPlan {
                mode: RenderMode::Curtain,
                curtain_style: CurtainStyle::SlateText,
            },
        )
        .expect("Curtain SlateText overlay render failed");
        let overlay_px = readback_bgra(&ctx, &rt_tex, 160, 90);
        assert_eq!(overlay_px[0], [42, 23, 15, 255]);
        assert_eq!(overlay_px[45 * 160 + 80], [250, 245, 240, 255]);
        comp.set_curtain_overlay_rgba(&ctx, 0, 0, &[])
            .expect("clearing curtain overlay should succeed");

        // 2. Single mode with shrink ContentSize < texture desc (checks stale padding exclusion)
        // Left 80x90 is pure green [0, 255, 0, 128]; right 80x90 is stale bright red [0, 0, 255, 255].
        // Passed size is (80, 90) so rendered pixels must have zero red bleed!
        let shrink_tex = create_bgra_source_texture(&ctx, 160, 90, |x, _y| {
            if x < 80 {
                [0, 255, 0, 128]
            } else {
                [0, 0, 255, 255]
            }
        });
        let frame = CapturedFrame {
            texture: shrink_tex,
            width: 80,
            height: 90,
            large_change: false,
        };
        comp.render_to_target(
            &ctx,
            &rtv,
            160,
            90,
            &RenderPlan {
                mode: RenderMode::Single {
                    tex: &frame.texture,
                    size: (frame.width, frame.height),
                },
                curtain_style: CurtainStyle::PureBlack,
            },
        )
        .expect("Single shrink render failed");
        let single_px = readback_bgra(&ctx, &rt_tex, 160, 90);
        // Centered 80x90 inside 160x90 starts at x=40..120; alpha forced to 255!
        assert_eq!(single_px[45 * 160 + 10], [0, 0, 0, 255]);
        assert_eq!(single_px[45 * 160 + 80], [0, 255, 0, 255]);
        assert_eq!(single_px[45 * 160 + 119], [0, 255, 0, 255]);

        // Also test 2x bilinear upscaling of shrunk sub-rect (80x90 inside 160x90 -> 320x180)
        // to prove `uv_max` clamping prevents bilinear bleed into stale right-half red texels!
        let (up_tex, up_rtv) = create_target_rtv(&ctx, 320, 180);
        comp.render_to_target(
            &ctx,
            &up_rtv,
            320,
            180,
            &RenderPlan {
                mode: RenderMode::Single {
                    tex: &frame.texture,
                    size: (frame.width, frame.height),
                },
                curtain_style: CurtainStyle::PureBlack,
            },
        )
        .expect("Upscaled Single shrink render failed");
        let up_px = readback_bgra(&ctx, &up_tex, 320, 180);
        // Centered 160x180 inside 320x180 covers x=80..240; check rightmost valid pixel x=239.
        assert_eq!(up_px[90 * 320 + 239], [0, 255, 0, 255]);
        assert_eq!(up_px[90 * 320 + 240], [0, 0, 0, 255]);

        // 3. Freeze textures (reuse same size + recreate on size change) & promote_freeze_b_to_a
        let tex_a = create_bgra_source_texture(&ctx, 64, 64, |_, _| [255, 0, 0, 255]); // blue
        let tex_b = create_bgra_source_texture(&ctx, 64, 64, |_, _| [0, 255, 0, 255]); // green
        comp.snapshot_slot_freeze(&ctx, SlotId::A, &tex_a, (64, 64))
            .expect("freeze A failed");
        // Reuse same size
        comp.snapshot_slot_freeze(&ctx, SlotId::A, &tex_a, (64, 64))
            .expect("freeze A reuse failed");
        comp.snapshot_slot_freeze(&ctx, SlotId::B, &tex_b, (64, 64))
            .expect("freeze B failed");
        assert_eq!(comp.freeze_texture(SlotId::A).unwrap().1, (64, 64));
        assert_eq!(comp.freeze_texture(SlotId::B).unwrap().1, (64, 64));

        // 4. Split mode rendering frozen A and B with 2px divider
        let (fa, sa) = comp.freeze_texture(SlotId::A).unwrap();
        let (fb, sb) = comp.freeze_texture(SlotId::B).unwrap();
        comp.render_to_target(
            &ctx,
            &rtv,
            160,
            90,
            &RenderPlan {
                mode: RenderMode::Split {
                    left: (fa, sa),
                    right: (fb, sb),
                    ratio: SplitRatio::Even50,
                },
                curtain_style: CurtainStyle::PureBlack,
            },
        )
        .expect("Split render failed");
        let split_px = readback_bgra(&ctx, &rt_tex, 160, 90);
        // Left pane center (x=40, y=45) is blue [255, 0, 0, 255]
        assert_eq!(split_px[45 * 160 + 40], [255, 0, 0, 255]);
        // 2px divider at x=79..81 is #1E293B -> BGRA [59, 41, 30, 255]
        assert_eq!(split_px[45 * 160 + 79], [59, 41, 30, 255]);
        // Right pane center (x=120, y=45) is green [0, 255, 0, 255]
        assert_eq!(split_px[45 * 160 + 120], [0, 255, 0, 255]);

        // Promote B -> A and clear
        comp.promote_freeze_b_to_a();
        assert!(comp.freeze_texture(SlotId::B).is_none());
        let (promoted_a, _) = comp
            .freeze_texture(SlotId::A)
            .expect("Slot A should hold promoted B texture");
        comp.render_to_target(
            &ctx,
            &rtv,
            160,
            90,
            &RenderPlan {
                mode: RenderMode::Single {
                    tex: promoted_a,
                    size: (64, 64),
                },
                curtain_style: CurtainStyle::PureBlack,
            },
        )
        .expect("Promoted Single render failed");
        let promoted_px = readback_bgra(&ctx, &rt_tex, 160, 90);
        assert_eq!(promoted_px[45 * 160 + 80], [0, 255, 0, 255]);

        // Also test recreating freeze texture on dimension change
        let tex_b_resized = create_bgra_source_texture(&ctx, 96, 48, |_, _| [0, 0, 255, 255]); // red
        comp.snapshot_slot_freeze(&ctx, SlotId::A, &tex_b_resized, (96, 48))
            .expect("freeze A recreate on resize failed");
        assert_eq!(comp.freeze_texture(SlotId::A).unwrap().1, (96, 48));

        comp.clear_freeze();
        assert!(comp.freeze_texture(SlotId::A).is_none());
        assert!(comp.freeze_texture(SlotId::B).is_none());

        // Tiny target (8x8) and zero-size target edge cases must not panic
        let (_tiny_tex, tiny_rtv) = create_target_rtv(&ctx, 8, 8);
        comp.render_to_target(
            &ctx,
            &tiny_rtv,
            8,
            8,
            &RenderPlan {
                mode: RenderMode::Standby,
                curtain_style: CurtainStyle::SlateText,
            },
        )
        .expect("8x8 Standby SlateText should not panic");
        comp.render_to_target(
            &ctx,
            &tiny_rtv,
            0,
            0,
            &RenderPlan {
                mode: RenderMode::Standby,
                curtain_style: CurtainStyle::SlateText,
            },
        )
        .expect("0x0 target should be a safe no-op");

        assert_no_d3d11_debug_warnings(&ctx);
    }

    #[test]
    fn crop_fit_shows_a_slightly_larger_source_bit_exact_with_even_edge_crop() {
        let ctx = D3d11Context::new(true).expect("D3d11Context::new(true) should succeed");
        let comp = StageCompositor::new(&ctx).expect("StageCompositor::new should succeed");
        // Every source pixel is unique, so any resampling or offset shows up.
        let src = create_bgra_source_texture(&ctx, 100, 50, |x, y| [x as u8, y as u8, 77, 255]);
        let plan = RenderPlan {
            mode: RenderMode::Single {
                tex: &src,
                size: (100, 50),
            },
            curtain_style: CurtainStyle::PureBlack,
        };
        let (rt, rtv) = create_target_rtv(&ctx, 96, 48);
        comp.render_to_target_with_fit(&ctx, &rtv, 96, 48, &plan, SingleFit::CropSlightOverflow)
            .expect("crop render failed");
        let px = readback_bgra(&ctx, &rt, 96, 48);
        // 4 columns and 2 rows too many: 2 come off the left and right, 1 off the top and bottom.
        for y in 0..48u32 {
            for x in 0..96u32 {
                assert_eq!(
                    px[(y * 96 + x) as usize],
                    [(x + 2) as u8, (y + 1) as u8, 77, 255],
                    "cropped pixel mismatch at ({x}, {y})"
                );
            }
        }

        // The default fit still shrinks the whole picture (no source pixel is cut off).
        comp.render_to_target(&ctx, &rtv, 96, 48, &plan)
            .expect("aspect-fit render failed");
        let fit_px = readback_bgra(&ctx, &rt, 96, 48);
        assert_ne!(fit_px, px, "AspectFit must not crop");

        // Far too large a source (scale < 0.9) is shrunk, not cropped, even in crop mode.
        let (rt_small, rtv_small) = create_target_rtv(&ctx, 50, 25);
        comp.render_to_target_with_fit(
            &ctx,
            &rtv_small,
            50,
            25,
            &plan,
            SingleFit::CropSlightOverflow,
        )
        .expect("large shrink render failed");
        let small = readback_bgra(&ctx, &rt_small, 50, 25);
        assert!(
            small[0][0] < 4,
            "a 2x shrink starts at the source's left edge: {:?}",
            small[0]
        );
        assert!(
            small[49][0] > 90,
            "and reaches its right edge: {:?}",
            small[49]
        );
        assert_no_d3d11_debug_warnings(&ctx);
    }

    #[test]
    fn compositor_point_1to1_is_bit_exact_and_bicubic_area_prevent_padding_bleed() {
        let ctx = D3d11Context::new(true).expect("D3d11Context::new(true) should succeed");
        let comp = StageCompositor::new(&ctx).expect("StageCompositor::new should succeed");

        // 1. Exact 1:1 64x64 checkerboard must reproduce every single pixel bit-for-bit.
        let checker = create_bgra_source_texture(&ctx, 64, 64, |x, y| {
            if (x + y) % 2 == 0 {
                [0, 0, 0, 255]
            } else {
                [255, 255, 255, 255]
            }
        });
        let (rt64, rtv64) = create_target_rtv(&ctx, 64, 64);
        comp.render_to_target(
            &ctx,
            &rtv64,
            64,
            64,
            &RenderPlan {
                mode: RenderMode::Single {
                    tex: &checker,
                    size: (64, 64),
                },
                curtain_style: CurtainStyle::PureBlack,
            },
        )
        .expect("1:1 checkerboard render failed");
        let px64 = readback_bgra(&ctx, &rt64, 64, 64);
        for y in 0..64u32 {
            for x in 0..64u32 {
                let expected = if (x + y) % 2 == 0 {
                    [0, 0, 0, 255]
                } else {
                    [255, 255, 255, 255]
                };
                assert_eq!(
                    px64[(y * 64 + x) as usize],
                    expected,
                    "1:1 pixel mismatch at ({x}, {y})"
                );
            }
        }

        // 2. Odd-height 64x63 checkerboard inside 64x64 must snap viewport to integer y and stay bit-exact.
        let checker_odd = create_bgra_source_texture(&ctx, 64, 63, |x, y| {
            if (x + y) % 2 == 0 {
                [0, 0, 0, 255]
            } else {
                [255, 255, 255, 255]
            }
        });
        comp.render_to_target(
            &ctx,
            &rtv64,
            64,
            64,
            &RenderPlan {
                mode: RenderMode::Single {
                    tex: &checker_odd,
                    size: (64, 63),
                },
                curtain_style: CurtainStyle::PureBlack,
            },
        )
        .expect("odd-height 1:1 checkerboard render failed");
        let px_odd = readback_bgra(&ctx, &rt64, 64, 64);
        // compute_aspect_fit(64, 63, 64x64) -> y = 0.5 -> snapped y = 1, h = 63.
        for y in 0..63u32 {
            for x in 0..64u32 {
                let expected = if (x + y) % 2 == 0 {
                    [0, 0, 0, 255]
                } else {
                    [255, 255, 255, 255]
                };
                assert_eq!(
                    px_odd[((y + 1) * 64 + x) as usize],
                    expected,
                    "odd-height 1:1 pixel mismatch at ({x}, {y})"
                );
            }
        }

        // 3. Fractional bicubic downscale (128x128 valid inside 160x128 padded -> 96x96)
        // must keep pure green with zero red bleed from stale padding x >= 128.
        let bicubic_src = create_bgra_source_texture(&ctx, 160, 128, |x, _| {
            if x < 128 {
                [0, 255, 0, 255]
            } else {
                [0, 0, 255, 255]
            }
        });
        let (rt96, rtv96) = create_target_rtv(&ctx, 96, 96);
        comp.render_to_target(
            &ctx,
            &rtv96,
            96,
            96,
            &RenderPlan {
                mode: RenderMode::Single {
                    tex: &bicubic_src,
                    size: (128, 128),
                },
                curtain_style: CurtainStyle::PureBlack,
            },
        )
        .expect("bicubic downscale failed");
        let px96 = readback_bgra(&ctx, &rt96, 96, 96);
        assert_eq!(px96[48 * 96 + 95], [0, 255, 0, 255]);

        // 4. Heavy >2x area downscale (160x90 valid inside 200x90 padded -> 40x22)
        // must stay pure green with zero red bleed from stale padding x >= 160.
        let area_src = create_bgra_source_texture(&ctx, 200, 90, |x, _| {
            if x < 160 {
                [0, 255, 0, 255]
            } else {
                [0, 0, 255, 255]
            }
        });
        let (rt40, rtv40) = create_target_rtv(&ctx, 40, 22);
        comp.render_to_target(
            &ctx,
            &rtv40,
            40,
            22,
            &RenderPlan {
                mode: RenderMode::Single {
                    tex: &area_src,
                    size: (160, 90),
                },
                curtain_style: CurtainStyle::PureBlack,
            },
        )
        .expect("area downscale failed");
        let px40 = readback_bgra(&ctx, &rt40, 40, 22);
        assert_eq!(px40[11 * 40 + 20], [0, 255, 0, 255]);
        assert_eq!(px40[11 * 40 + 38][2], 0);

        assert_no_d3d11_debug_warnings(&ctx);
    }
}

/// An immutable RGBA texture (`width`×`height`, `rgba` tightly packed) for drawing.
fn create_rgba_texture(
    ctx: &D3d11Context,
    width: u32,
    height: u32,
    rgba: &[u8],
    what: &str,
) -> Result<ID3D11Texture2D, RenderError> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_IMMUTABLE,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let init = D3D11_SUBRESOURCE_DATA {
        pSysMem: rgba.as_ptr().cast(),
        SysMemPitch: width * 4,
        SysMemSlicePitch: 0,
    };
    let mut tex: Option<ID3D11Texture2D> = None;
    // SAFETY: callers pass `rgba` with `width * height * 4` bytes; it lives across the call.
    unsafe {
        ctx.device()
            .CreateTexture2D(&desc, Some(&init), Some(&mut tex))
            .map_err(|e| map_d3d_resource_err(ctx, format!("CreateTexture2D({what}): {e}")))?;
    }
    tex.ok_or_else(|| RenderError::ResourceCreation(format!("missing {what} texture")))
}
