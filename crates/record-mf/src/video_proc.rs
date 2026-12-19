use std::mem::ManuallyDrop;

use windows::core::Interface;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, ID3D11VideoContext, ID3D11VideoDevice,
    ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator, ID3D11VideoProcessorInputView,
    ID3D11VideoProcessorOutputView, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE,
    D3D11_BOX, D3D11_SUBRESOURCE_DATA, D3D11_TEX2D_VPIV, D3D11_TEX2D_VPOV, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, D3D11_VIDEO_COLOR, D3D11_VIDEO_COLOR_0, D3D11_VIDEO_COLOR_RGBA,
    D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE, D3D11_VIDEO_PROCESSOR_COLOR_SPACE,
    D3D11_VIDEO_PROCESSOR_CONTENT_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC,
    D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_NOMINAL_RANGE_0_255,
    D3D11_VIDEO_PROCESSOR_NOMINAL_RANGE_16_235, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC,
    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_STREAM,
    D3D11_VIDEO_USAGE_OPTIMAL_QUALITY, D3D11_VPIV_DIMENSION_TEXTURE2D,
    D3D11_VPOV_DIMENSION_TEXTURE2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12, DXGI_RATIONAL, DXGI_SAMPLE_DESC,
};

use crate::geometry::place_frame_in_canvas;
use crate::RecordError;

#[inline]
fn rgb_to_y_bt709(r: i32, g: i32, b: i32) -> u8 {
    let y = 16 + (((11_966 * r + 40_254 * g + 4_064 * b) + 32_768) >> 16);
    y.clamp(16, 235) as u8
}

#[inline]
fn rgb_to_uv_bt709(r: i32, g: i32, b: i32) -> (u8, u8) {
    let u = ((128 << 16) - 6_596 * r - 22_189 * g + 28_785 * b + 32_768) >> 16;
    let v = ((128 << 16) + 28_785 * r - 26_146 * g - 2_639 * b + 32_768) >> 16;
    (u.clamp(16, 240) as u8, v.clamp(16, 240) as u8)
}

/// Converts a BGRA8 image (`src_w` x `src_h`, row stride `src_stride`) into a BT.709 studio-range
/// NV12 buffer (`dst_w` x `dst_h`) with aspect-fit letterboxing on pure black (`Y=16, U=128, V=128`).
pub(crate) fn bgra_to_nv12_bt709_cpu(
    bgra: &[u8],
    src_w: u32,
    src_h: u32,
    src_stride: usize,
    dst_w: u32,
    dst_h: u32,
    out_nv12: &mut [u8],
) {
    if dst_w == 0 || dst_h == 0 {
        return;
    }

    let dw = dst_w as usize;
    let dh = dst_h as usize;
    let Some(y_len) = dw.checked_mul(dh) else {
        return;
    };
    let Some(uv_len) = dw.checked_mul(dh / 2) else {
        return;
    };
    let Some(total_len) = y_len.checked_add(uv_len) else {
        return;
    };
    if out_nv12.len() < total_len {
        return;
    }

    let (y_plane, uv_plane) = out_nv12[..total_len].split_at_mut(y_len);
    y_plane.fill(16);
    for pair in uv_plane.as_chunks_mut::<2>().0 {
        pair[0] = 128;
        pair[1] = 128;
    }

    if src_w == 0 || src_h == 0 {
        return;
    }
    let Some(min_stride) = (src_w as usize).checked_mul(4) else {
        return;
    };
    if src_stride < min_stride {
        return;
    }
    let Some(last_row_off) = (src_h as usize - 1).checked_mul(src_stride) else {
        return;
    };
    let Some(required_bgra) = last_row_off.checked_add(min_stride) else {
        return;
    };
    if bgra.len() < required_bgra {
        return;
    }

    let placement = place_frame_in_canvas(src_w, src_h, dst_w, dst_h);
    let (fit_x, fit_y, fit_w, fit_h) = placement.dst;
    if fit_w == 0 || fit_h == 0 {
        return;
    }

    let fx = fit_x as usize;
    let fy = fit_y as usize;
    let fw = fit_w as usize;
    let fh = fit_h as usize;
    let (crop_x, crop_y, crop_w, crop_h) = placement.src;
    let (sx0, sy0) = (crop_x as usize, crop_y as usize);
    let (sw, sh) = (crop_w as usize, crop_h as usize);
    let src_row_of = |ly: usize| sy0 + (((ly as u64 * sh as u64) / fh as u64) as usize).min(sh - 1);

    let x_offsets: Vec<usize> = (0..fw)
        .map(|lx| (sx0 + (((lx as u64 * sw as u64) / fw as u64) as usize).min(sw - 1)) * 4)
        .collect();

    for ly in 0..fh {
        let sy = src_row_of(ly);
        let src_row = &bgra[sy * src_stride..sy * src_stride + min_stride];
        let dst_row = &mut y_plane[(fy + ly) * dw..(fy + ly + 1) * dw];
        for (lx, &off) in x_offsets.iter().enumerate() {
            let b = src_row[off] as i32;
            let g = src_row[off + 1] as i32;
            let r = src_row[off + 2] as i32;
            dst_row[fx + lx] = rgb_to_y_bt709(r, g, b);
        }
    }

    let sample_rgb = |dx: usize, dy: usize| -> (i32, i32, i32) {
        if dx < fx || dx >= fx + fw || dy < fy || dy >= fy + fh {
            return (0, 0, 0);
        }
        let lx = dx - fx;
        let ly = dy - fy;
        let sy = src_row_of(ly);
        let off = sy * src_stride + x_offsets[lx];
        (bgra[off + 2] as i32, bgra[off + 1] as i32, bgra[off] as i32)
    };

    let uv_rows = dh / 2;
    let uv_cols = dw / 2;
    let uv_col_start = fx / 2;
    let uv_col_end = (fx + fw).div_ceil(2).min(uv_cols);

    for uv_row in 0..uv_rows {
        let y0 = uv_row * 2;
        let y1 = y0 + 1;
        if y1 < fy || y0 >= fy + fh {
            continue;
        }
        let dst_uv_row = &mut uv_plane[uv_row * dw..(uv_row + 1) * dw];
        for uv_col in uv_col_start..uv_col_end {
            let x0 = uv_col * 2;
            let x1 = x0 + 1;
            let (r0, g0, b0) = sample_rgb(x0, y0);
            let (r1, g1, b1) = sample_rgb(x1, y0);
            let (r2, g2, b2) = sample_rgb(x0, y1);
            let (r3, g3, b3) = sample_rgb(x1, y1);
            let r = (r0 + r1 + r2 + r3 + 2) >> 2;
            let g = (g0 + g1 + g2 + g3 + 2) >> 2;
            let b = (b0 + b1 + b2 + b3 + 2) >> 2;
            let (u, v) = rgb_to_uv_bt709(r, g, b);
            dst_uv_row[x0] = u;
            dst_uv_row[x0 + 1] = v;
        }
    }
}

const fn video_processor_color_space(
    usage: u32,
    rgb_range: u32,
    ycbcr_matrix: u32,
    ycbcr_xvycc: u32,
    nominal_range: u32,
) -> D3D11_VIDEO_PROCESSOR_COLOR_SPACE {
    let bits = (usage & 0x1)
        | ((rgb_range & 0x1) << 1)
        | ((ycbcr_matrix & 0x1) << 2)
        | ((ycbcr_xvycc & 0x1) << 3)
        | ((nominal_range & 0x3) << 4);
    D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: bits }
}

/// Hardware-accelerated D3D11 video processor converting BGRA8 frames to BT.709 studio-range NV12.
pub(crate) struct GpuVideoProcessor {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    video_device: ID3D11VideoDevice,
    video_context: ID3D11VideoContext,
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    dst_w: u32,
    dst_h: u32,
    nv12_bind_flags: u32,
    copy_bgra_tex: Option<(u32, u32, DXGI_FORMAT, ID3D11Texture2D)>,
    black_bgra_tex: Option<ID3D11Texture2D>,
    #[cfg(all(test, feature = "win-integration"))]
    pub(crate) fail_next_convert: bool,
}

impl GpuVideoProcessor {
    /// Initializes an `ID3D11VideoProcessor` targeting a fixed `dst_w` x `dst_h` NV12 canvas.
    pub(crate) fn new(device: &ID3D11Device, dst_w: u32, dst_h: u32) -> Result<Self, RecordError> {
        if dst_w == 0 || dst_h == 0 || !dst_w.is_multiple_of(2) || !dst_h.is_multiple_of(2) {
            return Err(RecordError::EncoderInit(format!(
                "NV12 video processor dimensions must be positive even integers, got {dst_w}x{dst_h}"
            )));
        }

        let video_device: ID3D11VideoDevice = device.cast().map_err(|e| {
            RecordError::EncoderInit(format!(
                "ID3D11VideoDevice unavailable on D3D11 device: {e}"
            ))
        })?;
        // SAFETY: `device` is a valid `ID3D11Device` interface pointer.
        let context = unsafe { device.GetImmediateContext() }
            .map_err(|e| RecordError::EncoderInit(format!("GetImmediateContext failed: {e}")))?;
        let video_context: ID3D11VideoContext = context.cast().map_err(|e| {
            RecordError::EncoderInit(format!(
                "ID3D11VideoContext unavailable on D3D11 context: {e}"
            ))
        })?;

        let content_desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: DXGI_RATIONAL {
                Numerator: 60,
                Denominator: 1,
            },
            InputWidth: dst_w,
            InputHeight: dst_h,
            OutputFrameRate: DXGI_RATIONAL {
                Numerator: 60,
                Denominator: 1,
            },
            OutputWidth: dst_w,
            OutputHeight: dst_h,
            Usage: D3D11_VIDEO_USAGE_OPTIMAL_QUALITY,
        };

        // SAFETY: `content_desc` is fully initialized on stack.
        let enumerator = unsafe { video_device.CreateVideoProcessorEnumerator(&content_desc) }
            .map_err(|e| {
                RecordError::EncoderInit(format!("CreateVideoProcessorEnumerator failed: {e}"))
            })?;
        // SAFETY: `enumerator` was just created from `video_device`.
        let processor = unsafe { video_device.CreateVideoProcessor(&enumerator, 0) }
            .map_err(|e| RecordError::EncoderInit(format!("CreateVideoProcessor failed: {e}")))?;

        let nv12_bind_flags =
            probe_nv12_bind_flags(device, &video_device, &enumerator, dst_w, dst_h)?;

        let stream_cs = video_processor_color_space(
            0,
            0, // Full 0..255 RGB input
            0,
            0,
            D3D11_VIDEO_PROCESSOR_NOMINAL_RANGE_0_255.0 as u32,
        );
        let output_cs = video_processor_color_space(
            0,
            0,
            1, // BT.709 matrix
            0,
            D3D11_VIDEO_PROCESSOR_NOMINAL_RANGE_16_235.0 as u32, // Studio 16..235
        );
        let bg = D3D11_VIDEO_COLOR {
            Anonymous: D3D11_VIDEO_COLOR_0 {
                RGBA: D3D11_VIDEO_COLOR_RGBA {
                    R: 0.0,
                    G: 0.0,
                    B: 0.0,
                    A: 1.0,
                },
            },
        };

        // SAFETY: All COM objects belong to `device` and pointers remain live for each call.
        unsafe {
            video_context.VideoProcessorSetStreamFrameFormat(
                &processor,
                0,
                D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            );
            video_context.VideoProcessorSetStreamColorSpace(&processor, 0, &stream_cs);
            video_context.VideoProcessorSetOutputColorSpace(&processor, &output_cs);
            video_context.VideoProcessorSetOutputBackgroundColor(&processor, false, &bg);
        }

        Ok(Self {
            device: device.clone(),
            context,
            video_device,
            video_context,
            enumerator,
            processor,
            dst_w,
            dst_h,
            nv12_bind_flags,
            copy_bgra_tex: None,
            black_bgra_tex: None,
            #[cfg(all(test, feature = "win-integration"))]
            fail_next_convert: false,
        })
    }

    /// Converts the clamped `(0, 0, content_size.0, content_size.1)` region of `src_tex` into a
    /// freshly allocated BT.709 NV12 texture aspect-fit letterboxed on black inside `dst_w` x `dst_h`.
    pub(crate) fn convert_bgra_to_nv12(
        &mut self,
        src_tex: &ID3D11Texture2D,
        content_size: (u32, u32),
    ) -> Result<ID3D11Texture2D, RecordError> {
        #[cfg(all(test, feature = "win-integration"))]
        if self.fail_next_convert {
            self.fail_next_convert = false;
            return Err(RecordError::EncodeFailed(
                "injected gpu_proc conversion failure".into(),
            ));
        }

        let mut src_desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: `src_tex` is a valid `ID3D11Texture2D` and `src_desc` is stack-allocated.
        unsafe {
            src_tex.GetDesc(&mut src_desc);
        }

        let clamped_w = content_size.0.min(src_desc.Width);
        let clamped_h = content_size.1.min(src_desc.Height);

        let (nv12_tex, output_view) = create_nv12_target(
            &self.device,
            &self.video_device,
            &self.enumerator,
            self.dst_w,
            self.dst_h,
            self.nv12_bind_flags,
        )?;

        let placement = if clamped_w == 0 || clamped_h == 0 {
            None
        } else {
            Some(place_frame_in_canvas(
                clamped_w, clamped_h, self.dst_w, self.dst_h,
            ))
        };
        let (fit_x, fit_y, fit_w, fit_h) = placement.map_or((0, 0, 0, 0), |p| p.dst);
        let (crop_x, crop_y, crop_w, crop_h) =
            placement.map_or((0, 0, clamped_w, clamped_h), |p| p.src);

        let (input_view, src_rect, dst_rect) = if fit_w == 0 || fit_h == 0 {
            let black_tex = self.ensure_black_bgra_tex()?;
            let view = create_input_view(&self.video_device, &self.enumerator, &black_tex)?;
            (
                view,
                RECT {
                    left: 0,
                    top: 0,
                    right: 2,
                    bottom: 2,
                },
                RECT {
                    left: 0,
                    top: 0,
                    right: self.dst_w as i32,
                    bottom: self.dst_h as i32,
                },
            )
        } else {
            let view = match create_input_view(&self.video_device, &self.enumerator, src_tex) {
                Ok(v) => v,
                Err(_) => {
                    let copy_tex =
                        self.copy_to_internal_bgra(src_tex, &src_desc, clamped_w, clamped_h)?;
                    create_input_view(&self.video_device, &self.enumerator, &copy_tex)?
                }
            };
            (
                view,
                RECT {
                    left: crop_x as i32,
                    top: crop_y as i32,
                    right: (crop_x + crop_w) as i32,
                    bottom: (crop_y + crop_h) as i32,
                },
                RECT {
                    left: fit_x as i32,
                    top: fit_y as i32,
                    right: (fit_x + fit_w) as i32,
                    bottom: (fit_y + fit_h) as i32,
                },
            )
        };

        let target_rect = RECT {
            left: 0,
            top: 0,
            right: self.dst_w as i32,
            bottom: self.dst_h as i32,
        };

        let mut streams = [D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: true.into(),
            OutputIndex: 0,
            InputFrameOrField: 0,
            PastFrames: 0,
            FutureFrames: 0,
            ppPastSurfaces: std::ptr::null_mut(),
            pInputSurface: ManuallyDrop::new(Some(input_view)),
            ppFutureSurfaces: std::ptr::null_mut(),
            ppPastSurfacesRight: std::ptr::null_mut(),
            pInputSurfaceRight: ManuallyDrop::new(None),
            ppFutureSurfacesRight: std::ptr::null_mut(),
        }];

        // SAFETY: All rects and COM views remain valid for the duration of `VideoProcessorBlt`, and
        // `ManuallyDrop` on `pInputSurface` is dropped immediately afterwards to prevent leaks.
        let blt_res = unsafe {
            self.video_context.VideoProcessorSetStreamSourceRect(
                &self.processor,
                0,
                true,
                Some(&src_rect),
            );
            self.video_context.VideoProcessorSetStreamDestRect(
                &self.processor,
                0,
                true,
                Some(&dst_rect),
            );
            self.video_context.VideoProcessorSetOutputTargetRect(
                &self.processor,
                true,
                Some(&target_rect),
            );
            let res =
                self.video_context
                    .VideoProcessorBlt(&self.processor, &output_view, 0, &streams);
            ManuallyDrop::drop(&mut streams[0].pInputSurface);
            res
        };

        blt_res.map_err(|e| RecordError::EncodeFailed(format!("VideoProcessorBlt failed: {e}")))?;

        Ok(nv12_tex)
    }

    fn copy_to_internal_bgra(
        &mut self,
        src_tex: &ID3D11Texture2D,
        src_desc: &D3D11_TEXTURE2D_DESC,
        clamped_w: u32,
        clamped_h: u32,
    ) -> Result<ID3D11Texture2D, RecordError> {
        let needs_recreate = match &self.copy_bgra_tex {
            Some((w, h, fmt, _)) => {
                *w != src_desc.Width || *h != src_desc.Height || *fmt != src_desc.Format
            }
            None => true,
        };
        if needs_recreate {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: src_desc.Width,
                Height: src_desc.Height,
                MipLevels: 1,
                ArraySize: 1,
                Format: src_desc.Format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: 0,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut tex = None;
            // SAFETY: `desc` is valid and `tex` is a stack out-pointer.
            unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut tex)) }.map_err(|e| {
                RecordError::EncodeFailed(format!("CreateTexture2D BGRA copy fallback failed: {e}"))
            })?;
            let tex = tex.ok_or_else(|| {
                RecordError::EncodeFailed("CreateTexture2D BGRA copy returned None".into())
            })?;
            self.copy_bgra_tex = Some((src_desc.Width, src_desc.Height, src_desc.Format, tex));
        }

        let copy_tex = self
            .copy_bgra_tex
            .as_ref()
            .expect("copy_bgra_tex just initialized")
            .3
            .clone();
        let src_box = D3D11_BOX {
            left: 0,
            top: 0,
            front: 0,
            right: clamped_w,
            bottom: clamped_h,
            back: 1,
        };
        // SAFETY: `src_box` is clamped within both `src_tex` and `copy_tex` dimensions.
        unsafe {
            self.context
                .CopySubresourceRegion(&copy_tex, 0, 0, 0, 0, src_tex, 0, Some(&src_box));
        }
        Ok(copy_tex)
    }

    fn ensure_black_bgra_tex(&mut self) -> Result<ID3D11Texture2D, RecordError> {
        if let Some(tex) = &self.black_bgra_tex {
            return Ok(tex.clone());
        }
        let black_pixels = [0u8, 0, 0, 255].repeat(4);
        let desc = D3D11_TEXTURE2D_DESC {
            Width: 2,
            Height: 2,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: 0,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let init = D3D11_SUBRESOURCE_DATA {
            pSysMem: black_pixels.as_ptr().cast(),
            SysMemPitch: 8,
            SysMemSlicePitch: 16,
        };
        let mut tex = None;
        // SAFETY: `black_pixels` remains live for `CreateTexture2D`.
        unsafe {
            self.device
                .CreateTexture2D(&desc, Some(&init), Some(&mut tex))
        }
        .map_err(|e| {
            RecordError::EncodeFailed(format!("CreateTexture2D black BGRA failed: {e}"))
        })?;
        let tex = tex.ok_or_else(|| {
            RecordError::EncodeFailed("CreateTexture2D black BGRA returned None".into())
        })?;
        self.black_bgra_tex = Some(tex.clone());
        Ok(tex)
    }
}

fn probe_nv12_bind_flags(
    device: &ID3D11Device,
    video_device: &ID3D11VideoDevice,
    enumerator: &ID3D11VideoProcessorEnumerator,
    dst_w: u32,
    dst_h: u32,
) -> Result<u32, RecordError> {
    let candidates = [
        (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
        D3D11_BIND_RENDER_TARGET.0 as u32,
    ];
    let mut last_err = None;
    for flags in candidates {
        match create_nv12_target(device, video_device, enumerator, dst_w, dst_h, flags) {
            Ok(_) => return Ok(flags),
            Err(err) => last_err = Some(err),
        }
    }
    Err(last_err.unwrap_or_else(|| {
        RecordError::EncoderInit("no supported NV12 video processor bind flags".into())
    }))
}

fn create_nv12_target(
    device: &ID3D11Device,
    video_device: &ID3D11VideoDevice,
    enumerator: &ID3D11VideoProcessorEnumerator,
    dst_w: u32,
    dst_h: u32,
    bind_flags: u32,
) -> Result<(ID3D11Texture2D, ID3D11VideoProcessorOutputView), RecordError> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: dst_w,
        Height: dst_h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_NV12,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind_flags,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut tex = None;
    // SAFETY: `desc` is initialized and `tex` is a stack out-pointer.
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut tex)) }
        .map_err(|e| RecordError::EncoderInit(format!("CreateTexture2D NV12 failed: {e}")))?;
    let tex =
        tex.ok_or_else(|| RecordError::EncoderInit("CreateTexture2D NV12 returned None".into()))?;

    let vpov_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
        ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
        Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
            Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
        },
    };
    let mut output_view: Option<ID3D11VideoProcessorOutputView> = None;
    // SAFETY: `tex`, `enumerator`, `vpov_desc`, and `output_view` belong to the same device and are valid.
    unsafe {
        video_device.CreateVideoProcessorOutputView(
            &tex,
            enumerator,
            &vpov_desc,
            Some(&mut output_view),
        )
    }
    .map_err(|e| RecordError::EncoderInit(format!("CreateVideoProcessorOutputView failed: {e}")))?;
    let output_view = output_view.ok_or_else(|| {
        RecordError::EncoderInit("CreateVideoProcessorOutputView returned None".into())
    })?;

    Ok((tex, output_view))
}

fn create_input_view(
    video_device: &ID3D11VideoDevice,
    enumerator: &ID3D11VideoProcessorEnumerator,
    tex: &ID3D11Texture2D,
) -> Result<ID3D11VideoProcessorInputView, RecordError> {
    let vpiv_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
        FourCC: 0,
        ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
        Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
            Texture2D: D3D11_TEX2D_VPIV {
                MipSlice: 0,
                ArraySlice: 0,
            },
        },
    };
    let mut input_view: Option<ID3D11VideoProcessorInputView> = None;
    // SAFETY: `tex`, `enumerator`, `vpiv_desc`, and `input_view` belong to the same device and are valid.
    unsafe {
        video_device.CreateVideoProcessorInputView(
            tex,
            enumerator,
            &vpiv_desc,
            Some(&mut input_view),
        )
    }
    .map_err(|e| RecordError::EncodeFailed(format!("CreateVideoProcessorInputView failed: {e}")))?;
    input_view.ok_or_else(|| {
        RecordError::EncodeFailed("CreateVideoProcessorInputView returned None".into())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_solid_bgra(w: u32, h: u32, b: u8, g: u8, r: u8, a: u8) -> Vec<u8> {
        let mut buf = Vec::with_capacity((w as usize) * (h as usize) * 4);
        for _ in 0..(w as usize * h as usize) {
            buf.extend_from_slice(&[b, g, r, a]);
        }
        buf
    }

    fn nv12_pixel(nv12: &[u8], w: u32, h: u32, x: u32, y: u32) -> (u8, u8, u8) {
        let y_idx = (y as usize) * (w as usize) + (x as usize);
        let uv_base = (w as usize) * (h as usize);
        let uv_idx = uv_base + ((y as usize / 2) * (w as usize)) + ((x as usize / 2) * 2);
        (nv12[y_idx], nv12[uv_idx], nv12[uv_idx + 1])
    }

    fn assert_near(actual: u8, expected: u8, tol: u8, label: &str) {
        let diff = actual.abs_diff(expected);
        assert!(
            diff <= tol,
            "{label}: expected {expected}±{tol}, got {actual}"
        );
    }

    #[test]
    fn cpu_bgra_to_nv12_bt709_matches_reference_colors_and_letterboxes_resize() {
        let w = 16u32;
        let h = 16u32;
        let mut nv12 = vec![0u8; (w * h * 3 / 2) as usize];

        // Pure black -> (Y=16, U=128, V=128)
        let black = make_solid_bgra(w, h, 0, 0, 0, 255);
        bgra_to_nv12_bt709_cpu(&black, w, h, (w * 4) as usize, w, h, &mut nv12);
        assert_eq!(nv12_pixel(&nv12, w, h, 4, 4), (16, 128, 128));

        // Pure white -> (Y=235, U=128, V=128)
        let white = make_solid_bgra(w, h, 255, 255, 255, 255);
        bgra_to_nv12_bt709_cpu(&white, w, h, (w * 4) as usize, w, h, &mut nv12);
        assert_eq!(nv12_pixel(&nv12, w, h, 4, 4), (235, 128, 128));

        // Pure red (R=255, G=0, B=0) -> Y≈63, U≈102, V≈240
        let red = make_solid_bgra(w, h, 0, 0, 255, 255);
        bgra_to_nv12_bt709_cpu(&red, w, h, (w * 4) as usize, w, h, &mut nv12);
        let (ry, ru, rv) = nv12_pixel(&nv12, w, h, 4, 4);
        assert_near(ry, 63, 2, "red Y");
        assert_near(ru, 102, 2, "red U");
        assert_near(rv, 240, 2, "red V");

        // Pure blue (R=0, G=0, B=255) -> Y≈32, U≈240, V≈118
        let blue = make_solid_bgra(w, h, 255, 0, 0, 255);
        bgra_to_nv12_bt709_cpu(&blue, w, h, (w * 4) as usize, w, h, &mut nv12);
        let (by, bu, bv) = nv12_pixel(&nv12, w, h, 4, 4);
        assert_near(by, 32, 2, "blue Y");
        assert_near(bu, 240, 2, "blue U");
        assert_near(bv, 118, 2, "blue V");

        // Letterbox 100x50 red source into 128x128 canvas -> centered rect (0, 32, 128, 64)
        let dst_w = 128u32;
        let dst_h = 128u32;
        let mut letterboxed = vec![0u8; (dst_w * dst_h * 3 / 2) as usize];
        let src_red = make_solid_bgra(100, 50, 0, 0, 255, 255);
        bgra_to_nv12_bt709_cpu(&src_red, 100, 50, 100 * 4, dst_w, dst_h, &mut letterboxed);

        // Top and bottom black bars
        assert_eq!(nv12_pixel(&letterboxed, dst_w, dst_h, 0, 0), (16, 128, 128));
        assert_eq!(
            nv12_pixel(&letterboxed, dst_w, dst_h, 64, 30),
            (16, 128, 128)
        );
        assert_eq!(
            nv12_pixel(&letterboxed, dst_w, dst_h, 64, 96),
            (16, 128, 128)
        );
        assert_eq!(
            nv12_pixel(&letterboxed, dst_w, dst_h, 126, 126),
            (16, 128, 128)
        );

        // Centered content rect filled with BT.709 red
        let (cy, cu, cv) = nv12_pixel(&letterboxed, dst_w, dst_h, 64, 64);
        assert_near(cy, 63, 2, "letterbox center red Y");
        assert_near(cu, 102, 2, "letterbox center red U");
        assert_near(cv, 240, 2, "letterbox center red V");
    }

    #[test]
    fn cpu_bgra_to_nv12_copies_an_odd_sized_frame_one_to_one_onto_the_even_canvas() {
        // 41x21 frame, each column its own grey level; the canvas is 40x20.
        let (sw, sh) = (41u32, 21u32);
        let mut src = Vec::with_capacity((sw * sh * 4) as usize);
        for _y in 0..sh {
            for x in 0..sw {
                let v = (x * 6) as u8;
                src.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let (dw, dh) = (40u32, 20u32);
        let mut nv12 = vec![0u8; (dw * dh * 3 / 2) as usize];
        bgra_to_nv12_bt709_cpu(&src, sw, sh, (sw * 4) as usize, dw, dh, &mut nv12);
        for x in 0..dw {
            let v = (x * 6) as i32;
            let (y, _, _) = nv12_pixel(&nv12, dw, dh, x, 3);
            assert_eq!(
                y,
                rgb_to_y_bt709(v, v, v),
                "column {x} must be source column {x}"
            );
        }
    }

    #[test]
    fn cpu_bgra_to_nv12_guards_zero_and_short_buffers_without_panicking() {
        let mut tiny = [0u8; 4];
        bgra_to_nv12_bt709_cpu(&[], 0, 0, 0, 0, 0, &mut []);
        bgra_to_nv12_bt709_cpu(&[0u8; 16], 2, 2, 8, 16, 16, &mut tiny);

        let mut nv12 = vec![0u8; 16 * 16 * 3 / 2];
        bgra_to_nv12_bt709_cpu(&[0u8; 4], 16, 16, 64, 16, 16, &mut nv12);
        assert_eq!(nv12_pixel(&nv12, 16, 16, 0, 0), (16, 128, 128));
    }
}

#[cfg(all(test, feature = "win-integration"))]
mod win_tests {
    use super::*;
    use windows::Win32::Graphics::Direct3D::{
        D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
    };
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_USAGE_STAGING,
    };

    #[test]
    fn gpu_video_processor_outputs_bt709_studio_range_and_black_pillarbox() {
        let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
        let mut dev = None;
        let mut ctx = None;
        let created = unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                Some(&mut ctx),
            )
        };
        if created.is_err() {
            return;
        }
        let (device, ctx) = (dev.unwrap(), ctx.unwrap());
        let Ok(mut proc) = GpuVideoProcessor::new(&device, 320, 180) else {
            return;
        };

        // 200x180 solid pure red BGRA texture (pillarboxed at x=60..260 inside 320x180)
        let mut pixels = Vec::with_capacity(200 * 180 * 4);
        for _ in 0..(200 * 180) {
            pixels.extend_from_slice(&[0u8, 0, 255, 255]);
        }
        let src_desc = D3D11_TEXTURE2D_DESC {
            Width: 200,
            Height: 180,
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
        let init_data = D3D11_SUBRESOURCE_DATA {
            pSysMem: pixels.as_ptr().cast(),
            SysMemPitch: 200 * 4,
            SysMemSlicePitch: 200 * 180 * 4,
        };
        let mut src_tex = None;
        unsafe {
            device
                .CreateTexture2D(&src_desc, Some(&init_data), Some(&mut src_tex))
                .expect("CreateTexture2D src");
        }
        let src_tex = src_tex.unwrap();

        let nv12_tex = proc
            .convert_bgra_to_nv12(&src_tex, (200, 180))
            .expect("convert_bgra_to_nv12 should succeed");

        let staging_desc = D3D11_TEXTURE2D_DESC {
            Width: 320,
            Height: 180,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_NV12,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut staging = None;
        unsafe {
            device
                .CreateTexture2D(&staging_desc, None, Some(&mut staging))
                .expect("CreateTexture2D NV12 staging");
        }
        let staging = staging.unwrap();
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            ctx.CopyResource(&staging, &nv12_tex);
            ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .expect("Map NV12 staging");
        }

        let pitch = mapped.RowPitch as usize;
        let total_rows = 180 + 90;
        let slice =
            unsafe { std::slice::from_raw_parts(mapped.pData.cast::<u8>(), pitch * total_rows) };

        let sample_nv12 = |x: usize, y: usize| -> (u8, u8, u8) {
            let y_val = slice[y * pitch + x];
            let uv_row = 180 + (y / 2);
            let uv_col = (x / 2) * 2;
            (
                y_val,
                slice[uv_row * pitch + uv_col],
                slice[uv_row * pitch + uv_col + 1],
            )
        };

        let left_bar = sample_nv12(16, 90);
        let right_bar = sample_nv12(304, 90);
        let center_red = sample_nv12(160, 90);
        unsafe {
            ctx.Unmap(&staging, 0);
        }

        eprintln!(
            "GPU NV12 samples: left_bar={left_bar:?}, right_bar={right_bar:?}, center_red={center_red:?}"
        );

        assert!(
            left_bar.0.abs_diff(16) <= 3
                && left_bar.1.abs_diff(128) <= 3
                && left_bar.2.abs_diff(128) <= 3,
            "left pillarbox should be studio black (16, 128, 128), got {left_bar:?}"
        );
        assert!(
            right_bar.0.abs_diff(16) <= 3
                && right_bar.1.abs_diff(128) <= 3
                && right_bar.2.abs_diff(128) <= 3,
            "right pillarbox should be studio black (16, 128, 128), got {right_bar:?}"
        );
        assert!(
            center_red.0.abs_diff(63) <= 4
                && center_red.1.abs_diff(102) <= 4
                && center_red.2.abs_diff(240) <= 4,
            "center red should match BT.709 studio (63, 102, 240), got {center_red:?}"
        );
    }
}
