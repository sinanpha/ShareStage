use crate::{D3d11Context, RenderError, RenderPlan, StageCompositor};
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11RenderTargetView, ID3D11Texture2D, D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_FLAG_DO_NOT_WAIT, D3D11_MAP_READ, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::DXGI_ERROR_WAS_STILL_DRAWING;

pub const PIP_WIDTH: u32 = 240;
pub const PIP_HEIGHT: u32 = 135;
const PIP_MIN_INTERVAL: Duration = Duration::from_millis(50);

/// Fixed-interval throttle gate that disables sampling whenever PiP is hidden.
#[derive(Debug)]
pub struct PipRateLimiter {
    min_interval: Duration,
    last_sample: Option<Instant>,
}

impl PipRateLimiter {
    /// Creates a rate limiter permitting at most one sample per `min_interval`.
    pub fn new(min_interval: Duration) -> Self {
        Self {
            min_interval,
            last_sample: None,
        }
    }

    /// Returns `true` only when `pip_visible` is `true` and `min_interval` has elapsed.
    pub fn should_sample(&mut self, pip_visible: bool, now: Instant) -> bool {
        if !pip_visible {
            return false;
        }
        match self.last_sample {
            Some(prev) if now.saturating_duration_since(prev) < self.min_interval => false,
            _ => {
                self.last_sample = Some(now);
                true
            }
        }
    }
}

/// On-demand `240x135` D3D11-to-RGBA readback bridge using non-blocking ping-pong staging buffers.
pub struct PipDownsampler {
    pip_rt: ID3D11Texture2D,
    pip_rtv: ID3D11RenderTargetView,
    staging: [ID3D11Texture2D; 2],
    write_idx: usize,
    primed: [bool; 2],
    rate_limiter: PipRateLimiter,
}

impl PipDownsampler {
    /// Allocates the `240x135` BGRA8 render target and two `D3D11_USAGE_STAGING` readback buffers.
    pub fn new(ctx: &D3d11Context) -> Result<Self, RenderError> {
        let device = ctx.device();

        let rt_desc = D3D11_TEXTURE2D_DESC {
            Width: PIP_WIDTH,
            Height: PIP_HEIGHT,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut pip_rt: Option<ID3D11Texture2D> = None;
        // SAFETY: `rt_desc` defines a valid 240x135 BGRA8 render-target texture.
        unsafe {
            device
                .CreateTexture2D(&rt_desc, None, Some(&mut pip_rt))
                .map_err(|e| {
                    RenderError::ResourceCreation(format!("CreateTexture2D(pip_rt): {e}"))
                })?;
        }
        let pip_rt =
            pip_rt.ok_or_else(|| RenderError::ResourceCreation("missing pip_rt".into()))?;

        let mut pip_rtv: Option<ID3D11RenderTargetView> = None;
        // SAFETY: `pip_rt` has `D3D11_BIND_RENDER_TARGET`.
        unsafe {
            device
                .CreateRenderTargetView(&pip_rt, None, Some(&mut pip_rtv))
                .map_err(|e| {
                    RenderError::ResourceCreation(format!("CreateRenderTargetView(pip_rt): {e}"))
                })?;
        }
        let pip_rtv =
            pip_rtv.ok_or_else(|| RenderError::ResourceCreation("missing pip_rtv".into()))?;

        let staging_desc = D3D11_TEXTURE2D_DESC {
            Width: PIP_WIDTH,
            Height: PIP_HEIGHT,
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

        let staging_a = create_staging_texture(device, &staging_desc)?;
        let staging_b = create_staging_texture(device, &staging_desc)?;

        Ok(Self {
            pip_rt,
            pip_rtv,
            staging: [staging_a, staging_b],
            write_idx: 0,
            primed: [false, false],
            rate_limiter: PipRateLimiter::new(PIP_MIN_INTERVAL),
        })
    }

    /// Resets ping-pong staging priming flags so subsequent reads never surface stale frames.
    pub fn reset_priming(&mut self) {
        self.primed = [false, false];
    }

    /// Renders `plan` into the `240x135` PiP target when due and returns RGBA bytes if the prior staging buffer is ready.
    pub fn render_and_try_read_rgba(
        &mut self,
        ctx: &D3d11Context,
        comp: &StageCompositor,
        plan: &RenderPlan<'_>,
        pip_visible: bool,
        now: Instant,
    ) -> Option<Vec<u8>> {
        if !pip_visible {
            // Drop stale ping-pong flags so re-showing PiP never surfaces a pre-curtain frame.
            self.reset_priming();
            return None;
        }
        if !self.rate_limiter.should_sample(true, now) {
            return None;
        }

        if let Err(err) = comp.render_to_target(ctx, &self.pip_rtv, PIP_WIDTH, PIP_HEIGHT, plan) {
            tracing::warn!(error = ?err, "PiP render_to_target failed");
            return None;
        }

        let write_idx = self.write_idx;
        let read_idx = 1 - write_idx;

        // SAFETY: `staging[write_idx]` and `pip_rt` share identical 240x135 BGRA8 descriptors.
        unsafe {
            ctx.context()
                .CopyResource(&self.staging[write_idx], &self.pip_rt);
            ctx.context().Flush();
        }
        self.primed[write_idx] = true;
        self.write_idx = read_idx;

        if !self.primed[read_idx] {
            return None;
        }

        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: `staging[read_idx]` is a CPU-readable staging texture on `ctx`.
        let map_res = unsafe {
            ctx.context().Map(
                &self.staging[read_idx],
                0,
                D3D11_MAP_READ,
                D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32,
                Some(&mut mapped),
            )
        };

        match map_res {
            Ok(()) => {
                // SAFETY: `mapped.pData` stays valid until `Unmap` immediately below.
                let rgba = unsafe {
                    copy_bgra_rows_to_rgba(
                        mapped.pData.cast::<u8>(),
                        mapped.RowPitch as usize,
                        PIP_WIDTH,
                        PIP_HEIGHT,
                    )
                };
                // SAFETY: `staging[read_idx]` was mapped at subresource 0.
                unsafe { ctx.context().Unmap(&self.staging[read_idx], 0) };
                rgba
            }
            Err(err) if err.code() == DXGI_ERROR_WAS_STILL_DRAWING => None,
            Err(err) => {
                tracing::warn!(error = ?err, "PiP staging Map failed");
                None
            }
        }
    }
}

fn create_staging_texture(
    device: &windows::Win32::Graphics::Direct3D11::ID3D11Device,
    desc: &D3D11_TEXTURE2D_DESC,
) -> Result<ID3D11Texture2D, RenderError> {
    let mut tex: Option<ID3D11Texture2D> = None;
    // SAFETY: `desc` is a valid staging texture descriptor.
    unsafe {
        device
            .CreateTexture2D(desc, None, Some(&mut tex))
            .map_err(|e| RenderError::ResourceCreation(format!("CreateTexture2D(staging): {e}")))?;
    }
    tex.ok_or_else(|| RenderError::ResourceCreation("missing staging texture".into()))
}

unsafe fn copy_bgra_rows_to_rgba(
    ptr: *const u8,
    row_pitch: usize,
    width: u32,
    height: u32,
) -> Option<Vec<u8>> {
    let row_bytes = (width as usize).checked_mul(4)?;
    if ptr.is_null() || row_pitch < row_bytes || height == 0 {
        return None;
    }
    let h = height as usize;
    let valid_span = (h - 1).checked_mul(row_pitch)?.checked_add(row_bytes)?;
    let src = std::slice::from_raw_parts(ptr, valid_span);
    let mut rgba = Vec::with_capacity(row_bytes * h);
    for y in 0..h {
        let row = &src[y * row_pitch..y * row_pitch + row_bytes];
        for &[b, g, r, a] in row.as_chunks::<4>().0 {
            rgba.extend_from_slice(&[r, g, b, a]);
        }
    }
    Some(rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pip_rate_limiter_skips_when_hidden_and_throttles_to_20fps() {
        let mut lim = PipRateLimiter::new(Duration::from_millis(50));
        let t0 = Instant::now();
        assert!(!lim.should_sample(false, t0));
        assert!(lim.should_sample(true, t0));
        assert!(!lim.should_sample(true, t0 + Duration::from_millis(20)));
        assert!(lim.should_sample(true, t0 + Duration::from_millis(55)));
    }

    #[test]
    fn bgra_row_pitch_copy_respects_stride_and_swizzles_to_rgba() {
        let width = 3u32;
        let height = 2u32;
        let row_pitch = 16usize; // 12 valid bytes + 4 bytes padding
        let mut buf = vec![0xAAu8; row_pitch + (width as usize * 4)];
        // Row 0: [B=1, G=2, R=3, A=255], [B=4, G=5, R=6, A=255], [B=7, G=8, R=9, A=255]
        buf[0..12].copy_from_slice(&[1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255]);
        // Row 1 starts at offset 16 (last row ends at offset 28, no trailing padding required)
        buf[16..28].copy_from_slice(&[10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255]);

        let rgba = unsafe { copy_bgra_rows_to_rgba(buf.as_ptr(), row_pitch, width, height) }
            .expect("copy should succeed");
        assert_eq!(
            rgba,
            vec![
                3, 2, 1, 255, 6, 5, 4, 255, 9, 8, 7, 255, // row 0
                30, 20, 10, 255, 60, 50, 40, 255, 90, 80, 70, 255, // row 1
            ]
        );
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn pip_downsampler_renders_and_converts_bgra_to_rgba() {
        use crate::{CurtainStyle, RenderMode};
        use windows::Win32::Graphics::Direct3D11::{
            ID3D11Texture2D, D3D11_BIND_SHADER_RESOURCE, D3D11_SUBRESOURCE_DATA,
            D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
        };
        use windows::Win32::Graphics::Dxgi::Common::{
            DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
        };

        let ctx = D3d11Context::new(true).expect("D3d11Context::new(true) should succeed");
        let comp = StageCompositor::new(&ctx).expect("StageCompositor::new should succeed");
        let mut pip = PipDownsampler::new(&ctx).expect("PipDownsampler::new should succeed");

        let t0 = Instant::now();
        let curtain_plan = RenderPlan {
            mode: RenderMode::Curtain,
            curtain_style: CurtainStyle::SlateText,
        };

        // Zero work when hidden
        assert!(pip
            .render_and_try_read_rgba(&ctx, &comp, &curtain_plan, false, t0)
            .is_none());

        // First visible sample primes staging[0]
        assert!(pip
            .render_and_try_read_rgba(&ctx, &comp, &curtain_plan, true, t0)
            .is_none());

        // Throttled (< 50ms) returns None without touching GPU
        assert!(pip
            .render_and_try_read_rgba(
                &ctx,
                &comp,
                &curtain_plan,
                true,
                t0 + Duration::from_millis(20),
            )
            .is_none());

        // Wait for GPU fence readiness across 50ms throttled samples
        let mut sample_now = t0 + Duration::from_millis(50);
        let mut slate_rgba = None;
        for _ in 0..50 {
            if let Some(bytes) =
                pip.render_and_try_read_rgba(&ctx, &comp, &curtain_plan, true, sample_now)
            {
                slate_rgba = Some(bytes);
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
            sample_now += Duration::from_millis(50);
        }
        let slate_rgba = slate_rgba.expect("expected RGBA output from PipDownsampler");
        assert_eq!(slate_rgba.len(), (PIP_WIDTH * PIP_HEIGHT * 4) as usize);
        assert_eq!(slate_rgba.len(), 129_600);
        // Corner pixel (0,0) in RGBA for #0F172A must be [15, 23, 42, 255]
        assert_eq!(&slate_rgba[0..4], &[15, 23, 42, 255]);

        // Now verify BGRA -> RGBA conversion on pure red source (BGRA [0, 0, 255, 255] -> RGBA [255, 0, 0, 255])
        let red_pixels = vec![[0u8, 0, 255, 255]; 16 * 9];
        let raw_bytes: Vec<u8> = red_pixels.into_iter().flatten().collect();
        let tex_desc = D3D11_TEXTURE2D_DESC {
            Width: 16,
            Height: 9,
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
            pSysMem: raw_bytes.as_ptr().cast(),
            SysMemPitch: 16 * 4,
            SysMemSlicePitch: 0,
        };
        let mut red_tex: Option<ID3D11Texture2D> = None;
        unsafe {
            ctx.device()
                .CreateTexture2D(&tex_desc, Some(&init), Some(&mut red_tex))
                .expect("CreateTexture2D red_tex failed");
        }
        let red_tex = red_tex.expect("red_tex missing");
        let single_plan = RenderPlan {
            mode: RenderMode::Single {
                tex: &red_tex,
                size: (16, 9),
            },
            curtain_style: CurtainStyle::PureBlack,
        };

        // Reset primed state via hidden call so stale curtain frame isn't returned after re-showing
        assert!(pip
            .render_and_try_read_rgba(&ctx, &comp, &single_plan, false, sample_now)
            .is_none());

        sample_now += Duration::from_millis(50);
        assert!(pip
            .render_and_try_read_rgba(&ctx, &comp, &single_plan, true, sample_now)
            .is_none());
        let mut red_rgba = None;
        for _ in 0..50 {
            sample_now += Duration::from_millis(50);
            if let Some(bytes) =
                pip.render_and_try_read_rgba(&ctx, &comp, &single_plan, true, sample_now)
            {
                red_rgba = Some(bytes);
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let red_rgba = red_rgba.expect("expected Single RGBA output from PipDownsampler");
        assert_eq!(red_rgba.len(), 129_600);
        assert_eq!(&red_rgba[0..4], &[255, 0, 0, 255]);
    }
}
