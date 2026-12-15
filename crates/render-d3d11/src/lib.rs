pub mod compositor;
pub mod device;
pub mod pip;
pub mod shaders;

pub use compositor::{CurtainStyle, RenderMode, RenderPlan, StageCompositor};
pub use device::D3d11Context;
pub use pip::{PipDownsampler, PipRateLimiter, PIP_HEIGHT, PIP_WIDTH};
pub use shaders::{compile_embedded_shaders, CompiledShaders};

/// Errors returned by the D3D11 renderer, shader compiler, and output sinks.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("D3D11 device creation failed: {0}")]
    DeviceCreation(String),
    #[error("D3D11 device removed")]
    DeviceRemoved,
    #[error("HLSL shader compilation failed: {0}")]
    ShaderCompile(String),
    #[error("D3D11 resource creation failed: {0}")]
    ResourceCreation(String),
    #[error("Swapchain present failed: {0}")]
    PresentFailed(String),
    #[error("Output window creation failed: {0}")]
    WindowCreation(String),
}
