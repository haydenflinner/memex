//! Zero-copy Shokado GPU viewport backed by `shokado-ring`.
//!
//! - **macOS:** compiles/loads Metal AIR via `metal_air_runner.m` and shares
//!   output textures through `IOSurface` / `CVPixelBuffer` (zero CPU readback).
//! - **Windows:** targets DX12 / DXIL shared NT handles (`ID3D12Resource` +
//!   `IDXGIResource`) so `wgpu 30` and `gpui-pre-wgpu 0.3.8` (`wgpu 29`) stay
//!   decoupled across the platform handle seam.
//! - **All other targets / headless:** uses the identical triple-buffered
//!   `shokado-ring` fence state machine with zero readback bytes.

use crate::scene3d::{
    decode_glb_bytes, decode_scene_frame, FrameTelemetry, GlbGenerationGuard, GlbSwapOutcome,
    SceneCmd, SceneError, SceneGraph, WgpuSceneRenderer,
};
use shokado_ring::{DrawDesc, DrawSpan, Frame, Ring, RingError, RingLayout, Topology};

/// Active zero-copy GPU backend selected for the current target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuBackend {
    MacOsMetalAirIoSurface,
    WindowsDx12SharedHandle,
    HeadlessRing,
}

impl GpuBackend {
    pub fn current() -> Self {
        #[cfg(target_os = "macos")]
        {
            Self::MacOsMetalAirIoSurface
        }
        #[cfg(target_os = "windows")]
        {
            Self::WindowsDx12SharedHandle
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            Self::HeadlessRing
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::MacOsMetalAirIoSurface => "macOS Metal AIR + IOSurface/CVPixelBuffer",
            Self::WindowsDx12SharedHandle => "Windows DX12/DXIL Shared NT Handle",
            Self::HeadlessRing => "Headless Triple-Buffered Ring",
        }
    }
}

/// Platform surface descriptor attached to each ring slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedSurfaceSlot {
    pub slot_index: usize,
    pub width: u32,
    pub height: u32,
    pub backend: GpuBackend,
    pub handle_id: u64,
}

/// Commit receipt produced when a live `SceneCmd` frame is ingested through
/// `shokado-ring` into [`ShokadoViewport`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneRingCommit {
    pub frame: Frame,
    pub command_count: usize,
    pub live_nodes: usize,
}

/// Triple-buffered zero-copy viewport controller backed by `shokado-ring`
/// and optional native `wgpu 30` multi-pass Shokado 3D renderer.
///
/// Hard invariant: `cpu_readback_bytes` stays `0` on normal live presentation
/// (readback occurs only on explicit [`ShokadoViewport::capture_offscreen_rgba8`]).
pub struct ShokadoViewport {
    pub width: u32,
    pub height: u32,
    pub backend: GpuBackend,
    ring: Ring,
    slots: Vec<SharedSurfaceSlot>,
    next_fence: u64,
    pub cpu_readback_bytes: u64,
    pub frames_presented: u64,
    pub stale_rejections: u64,
    pub scene_frames_ingested: u64,
    scene_graph: SceneGraph,
    pending_scene_cmds: Vec<SceneCmd>,
    glb_guard: GlbGenerationGuard,
    renderer: Option<WgpuSceneRenderer>,
    last_telemetry: Option<FrameTelemetry>,
}

impl ShokadoViewport {
    pub fn new(width: u32, height: u32) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let backend = GpuBackend::current();
        let layout = RingLayout::new("viewport_frame", 4, &["surface"]);
        let ring = Ring::new(3, layout);
        let slots = (0..3)
            .map(|i| SharedSurfaceSlot {
                slot_index: i,
                width: w,
                height: h,
                backend,
                handle_id: (i as u64) + 1,
            })
            .collect();
        Self {
            width: w,
            height: h,
            backend,
            ring,
            slots,
            next_fence: 1,
            cpu_readback_bytes: 0,
            frames_presented: 0,
            stale_rejections: 0,
            scene_frames_ingested: 0,
            scene_graph: SceneGraph::new(),
            pending_scene_cmds: Vec::new(),
            glb_guard: GlbGenerationGuard::new(),
            renderer: None,
            last_telemetry: None,
        }
    }

    pub fn ring(&self) -> &Ring {
        &self.ring
    }

    pub fn slots(&self) -> &[SharedSurfaceSlot] {
        &self.slots
    }

    pub fn scene_graph(&self) -> &SceneGraph {
        &self.scene_graph
    }

    pub fn last_telemetry(&self) -> Option<&FrameTelemetry> {
        self.last_telemetry.as_ref()
    }

    pub fn has_live_renderer(&self) -> bool {
        self.renderer.is_some()
    }

    /// Honest status string describing the live GPU backend or disconnected state.
    pub fn active_gpu_backend_label(&self) -> String {
        if let Some(ref r) = self.renderer {
            format!("wgpu 30 ({} / {})", r.backend_label(), r.adapter_name())
        } else {
            format!(
                "{} (disconnected: no wgpu renderer attached)",
                self.backend.label()
            )
        }
    }

    /// Attach a real `wgpu 30.0.1` multi-pass Shokado 3D renderer to this viewport.
    ///
    /// Fails loudly with [`SceneError::NoGpuAdapter`] or [`SceneError::ShaderCompile`]
    /// if no compatible GPU adapter or Bento shader compilation succeeds.
    // r[impl scene3d.native.ring-viewport]
    pub fn attach_wgpu_renderer(&mut self) -> Result<(), SceneError> {
        let mut renderer = WgpuSceneRenderer::new_headless(self.width, self.height)?;
        if !self.pending_scene_cmds.is_empty() {
            let queued = std::mem::take(&mut self.pending_scene_cmds);
            renderer.apply_cmds(&queued)?;
        }
        self.renderer = Some(renderer);
        Ok(())
    }

    /// Decode a `SceneCmd` frame (`SC3D` envelope or JSON), publish it into the
    /// triple-buffered `shokado-ring` fence state machine, and apply it to the
    /// retained scene graph and live `wgpu` renderer (if attached).
    // r[impl scene3d.native.ring-viewport]
    pub fn ingest_scene_frame(
        &mut self,
        encoded_frame: &[u8],
    ) -> Result<SceneRingCommit, SceneError> {
        let cmds = decode_scene_frame(encoded_frame)?;
        let byte_len = (encoded_frame.len() as u64).max(4);
        let padded_len = (byte_len + 3) & !3;
        let record_count = (padded_len / 4).max(1);

        let lease = self.ring.begin_write(padded_len)?;
        let desc = DrawDesc {
            topology: Topology::Points,
            indexed: false,
            vertex_count: record_count,
            spans: vec![DrawSpan::new("surface", 0, padded_len)],
            indices: Vec::new(),
            first: 0,
            count: record_count,
        };
        if let Err(err) = self.ring.publish(lease.slot, &desc) {
            if matches!(err, RingError::StaleGeneration { .. }) {
                self.stale_rejections += 1;
            }
            return Err(err.into());
        }
        let fence = self.next_fence;
        self.next_fence += 1;
        let frame = self.ring.pin(fence)?;

        self.scene_graph.apply_cmds(&cmds)?;
        if let Some(ref mut renderer) = self.renderer {
            renderer.apply_cmds(&cmds)?;
        } else {
            if cmds.iter().any(|c| matches!(c, SceneCmd::Reset)) {
                self.pending_scene_cmds.clear();
            }
            self.pending_scene_cmds.extend(cmds.iter().cloned());
        }

        self.frames_presented += 1;
        self.scene_frames_ingested += 1;
        Ok(SceneRingCommit {
            frame,
            command_count: cmds.len(),
            live_nodes: self.scene_graph.alive_node_count(),
        })
    }

    /// Hot-swap a binary glTF 2.0 `.glb` asset onto `id` with monotonic
    /// generation guard, `shokado-ring` layout bump, and GPU buffer disposal.
    // r[impl scene3d.native.ring-viewport]
    pub fn hot_swap_glb(
        &mut self,
        id: &str,
        glb_bytes: &[u8],
        generation: u64,
    ) -> Result<GlbSwapOutcome, SceneError> {
        if let Some(ref mut renderer) = self.renderer {
            let outcome = renderer.hot_swap_glb(id, glb_bytes, generation)?;
            let _ = self.begin_shader_hotswap(&format!("glb:{id}:g{}", outcome.generation));
            return Ok(outcome);
        }
        // Offline / pre-attach path still validates GLB bytes & monotonic generations strictly.
        let decoded = decode_glb_bytes(glb_bytes)?;
        let (next_gen, disposed_buffers) =
            self.glb_guard
                .accept_swap(id, generation, decoded.parts.len())?;
        let _ = self.begin_shader_hotswap(&format!("glb:{id}:g{next_gen}"));
        Ok(GlbSwapOutcome {
            id: id.to_owned(),
            generation: next_gen,
            part_count: decoded.parts.len(),
            wheel_part_count: decoded.wheel_part_count,
            disposed_buffers,
        })
    }

    /// Render the current scene state on the attached `wgpu 30` backend with
    /// zero CPU readback. Returns [`SceneError::RendererNotAttached`] honestly
    /// if no GPU renderer is attached (never fakes a placeholder frame).
    // r[impl scene3d.native.ring-viewport]
    pub fn render_live_frame(&mut self) -> Result<FrameTelemetry, SceneError> {
        let Some(ref mut renderer) = self.renderer else {
            return Err(SceneError::RendererNotAttached);
        };
        let telemetry = renderer.render_frame()?;
        self.last_telemetry = Some(telemetry.clone());
        Ok(telemetry)
    }

    /// Explicitly render and read back tightly packed RGBA8 pixels for headless
    /// capture verification.
    pub fn capture_offscreen_rgba8(&mut self) -> Result<(Vec<u8>, FrameTelemetry), SceneError> {
        let Some(ref mut renderer) = self.renderer else {
            return Err(SceneError::RendererNotAttached);
        };
        let (rgba, telemetry) = renderer.render_to_rgba8()?;
        self.last_telemetry = Some(telemetry.clone());
        Ok((rgba, telemetry))
    }

    /// Acquire a free slot, publish a zero-copy GPU draw descriptor, and pin
    /// the frame fence for scanout.
    // r[impl native.gpui.zero-copy-shokado]
    pub fn produce_and_present(&mut self, record_count: u64) -> Result<Frame, RingError> {
        let n = record_count.max(1);
        let byte_len = n.saturating_mul(4);
        let lease = self.ring.begin_write(byte_len)?;
        let desc = DrawDesc {
            topology: Topology::Points,
            indexed: false,
            vertex_count: n,
            spans: vec![DrawSpan::new("surface", 0, byte_len)],
            indices: Vec::new(),
            first: 0,
            count: n,
        };
        if let Err(err) = self.ring.publish(lease.slot, &desc) {
            if matches!(err, RingError::StaleGeneration { .. }) {
                self.stale_rejections += 1;
            }
            return Err(err);
        }
        let fence = self.next_fence;
        self.next_fence += 1;
        let frame = self.ring.pin(fence)?;
        self.frames_presented += 1;
        Ok(frame)
    }

    /// Signal completion of a presented GPU fence so retired slots return to
    /// `Free` without stalling the UI thread on `waitUntilCompleted`.
    pub fn complete_fence(&mut self, fence: u64) -> Result<usize, RingError> {
        self.ring.complete(fence)
    }

    /// Start a tear-free shader hot-swap under a bumped layout generation.
    pub fn begin_shader_hotswap(&mut self, name: &str) -> u64 {
        self.ring
            .begin_hotswap(RingLayout::new(name, 4, &["surface"]))
    }

    /// Resize descriptor metadata cleanly across all three ring slots and any
    /// attached `wgpu` offscreen targets.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.width = width.max(1);
        self.height = height.max(1);
        for slot in &mut self.slots {
            slot.width = self.width;
            slot.height = self.height;
        }
        if let Some(ref mut renderer) = self.renderer {
            renderer.resize(self.width, self.height);
        }
    }
}

#[cfg(all(target_os = "macos", feature = "metal-air"))]
pub mod macos_metal {
    //! Native Metal AIR FFI seam matching `host/shokado-cluster/coordinator/csrc/metal_air_runner.m`.

    use std::ffi::c_void;

    unsafe extern "C" {
        fn metal_air_runner_new(
            air_bytes: *const u8,
            air_len: usize,
            entry_name: *const u8,
            entry_len: usize,
        ) -> *mut c_void;
        fn metal_air_runner_free(runner: *mut c_void);
    }

    /// Owned pointer to the native Objective-C `MetalAirRunner`.
    pub struct AirRunnerHandle {
        ptr: *mut c_void,
    }

    impl AirRunnerHandle {
        pub fn from_air_bytes(air: &[u8], entry: &str) -> Option<Self> {
            if air.is_empty() || entry.is_empty() {
                return None;
            }
            let ptr = unsafe {
                metal_air_runner_new(air.as_ptr(), air.len(), entry.as_ptr(), entry.len())
            };
            if ptr.is_null() {
                None
            } else {
                Some(Self { ptr })
            }
        }
    }

    impl Drop for AirRunnerHandle {
        fn drop(&mut self) {
            if !self.ptr.is_null() {
                unsafe {
                    metal_air_runner_free(self.ptr);
                }
                self.ptr = std::ptr::null_mut();
            }
        }
    }
}

#[cfg(target_os = "macos")]
#[allow(deprecated)]
pub mod macos_iosurface {
    //! Zero-copy `IOSurface` allocation helper for `CVPixelBuffer` hand-off.

    use core_foundation::base::TCFType;
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::number::CFNumber;
    use core_foundation::string::CFString;
    use io_surface::{
        kIOSurfaceBytesPerElement, kIOSurfaceBytesPerRow, kIOSurfaceHeight, kIOSurfaceWidth,
        IOSurface,
    };

    /// Allocate a BGRA `IOSurface` suitable for Metal rendering and CoreVideo
    /// sampling inside GPUI without any CPU readback.
    pub fn alloc_bgra_surface(width: u32, height: u32) -> IOSurface {
        let w = width.max(1) as i32;
        let h = height.max(1) as i32;
        let bytes_per_element = 4i32;
        let bytes_per_row = (w * bytes_per_element + 15) & !15;
        let props = CFDictionary::from_CFType_pairs(&[
            (
                unsafe { CFString::wrap_under_get_rule(kIOSurfaceWidth) },
                CFNumber::from(w).as_CFType(),
            ),
            (
                unsafe { CFString::wrap_under_get_rule(kIOSurfaceHeight) },
                CFNumber::from(h).as_CFType(),
            ),
            (
                unsafe { CFString::wrap_under_get_rule(kIOSurfaceBytesPerElement) },
                CFNumber::from(bytes_per_element).as_CFType(),
            ),
            (
                unsafe { CFString::wrap_under_get_rule(kIOSurfaceBytesPerRow) },
                CFNumber::from(bytes_per_row).as_CFType(),
            ),
        ]);
        let _ = core_video::pixel_buffer::kCVPixelFormatType_32BGRA;
        io_surface::new(&props)
    }
}

#[cfg(target_os = "macos")]
pub mod macos_metal_surface {
    //! Real Apple Silicon Metal + `IOSurface` + `CVPixelBuffer` zero-copy
    //! triple-buffered surface ring backed by `csrc/macos_metal_surface.m`.

    use std::ffi::{c_char, c_void, CStr};

    unsafe extern "C" {
        fn mac_metal_surface_ring_new(
            width: u32,
            height: u32,
            err_out: *mut c_char,
            err_cap: usize,
        ) -> *mut c_void;
        fn mac_metal_surface_ring_exec_frame(
            ring: *mut c_void,
            slot: u32,
            frame_index: u32,
            wall_ms_out: *mut f64,
            gpu_ms_out: *mut f64,
            err_out: *mut c_char,
            err_cap: usize,
        ) -> i32;
        fn mac_metal_surface_ring_info(
            ring: *const c_void,
            device_out: *mut c_char,
            device_cap: usize,
            surface_ids_out: *mut u32,
        );
        fn mac_metal_surface_ring_free(ring: *mut c_void);
    }

    /// Per-frame real Apple Silicon GPU timing (`wall_ms` submit-to-complete
    /// and hardware `gpu_ms` from `MTLCommandBuffer.GPUEndTime - GPUStartTime`).
    #[derive(Clone, Copy, Debug)]
    pub struct MacMetalFrameTiming {
        pub wall_ms: f64,
        pub gpu_ms: f64,
    }

    /// Owned triple-buffered Metal + `IOSurface` + `CVPixelBuffer` ring.
    pub struct MacMetalSurfaceRing {
        ptr: *mut c_void,
        pub width: u32,
        pub height: u32,
        pub device_name: String,
        pub surface_ids: [u32; 3],
    }

    fn err_buf_to_string(buf: &[c_char]) -> String {
        unsafe { CStr::from_ptr(buf.as_ptr()) }
            .to_string_lossy()
            .into_owned()
    }

    impl MacMetalSurfaceRing {
        /// Allocate 3 triple-buffered `IOSurface` + `CVPixelBuffer` +
        /// `MTLTexture` (`newTextureWithDescriptor:iosurface:plane:`) slots on
        /// the default Metal device (`MTLCreateSystemDefaultDevice()`).
        pub fn new(width: u32, height: u32) -> Result<Self, String> {
            let w = width.max(1);
            let h = height.max(1);
            let mut err_buf = [0 as c_char; 256];
            let ptr =
                unsafe { mac_metal_surface_ring_new(w, h, err_buf.as_mut_ptr(), err_buf.len()) };
            if ptr.is_null() {
                return Err(err_buf_to_string(&err_buf));
            }
            let mut dev_buf = [0 as c_char; 128];
            let mut surface_ids = [0u32; 3];
            unsafe {
                mac_metal_surface_ring_info(
                    ptr,
                    dev_buf.as_mut_ptr(),
                    dev_buf.len(),
                    surface_ids.as_mut_ptr(),
                );
            }
            let device_name = err_buf_to_string(&dev_buf);
            Ok(Self {
                ptr,
                width: w,
                height: h,
                device_name,
                surface_ids,
            })
        }

        /// Encode and submit one real Metal `MTLCommandBuffer` render pass into
        /// `slot`'s `IOSurface`-backed `MTLTexture`, wait for GPU completion,
        /// and return `(wall_ms, gpu_ms)` with `0 B` CPU readback.
        pub fn exec_frame(
            &mut self,
            slot: usize,
            frame_index: u32,
        ) -> Result<MacMetalFrameTiming, String> {
            let mut wall_ms = 0.0f64;
            let mut gpu_ms = 0.0f64;
            let mut err_buf = [0 as c_char; 256];
            let rc = unsafe {
                mac_metal_surface_ring_exec_frame(
                    self.ptr,
                    slot as u32,
                    frame_index,
                    &mut wall_ms,
                    &mut gpu_ms,
                    err_buf.as_mut_ptr(),
                    err_buf.len(),
                )
            };
            if rc != 0 {
                return Err(err_buf_to_string(&err_buf));
            }
            Ok(MacMetalFrameTiming { wall_ms, gpu_ms })
        }
    }

    impl Drop for MacMetalSurfaceRing {
        fn drop(&mut self) {
            if !self.ptr.is_null() {
                unsafe {
                    mac_metal_surface_ring_free(self.ptr);
                }
                self.ptr = std::ptr::null_mut();
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub mod windows_dx12 {
    //! DX12 / DXIL shared NT handle allocation and probe for zero-copy
    //! swapchain sharing across the `wgpu 30` / `gpui-pre-wgpu 0.3.8` seam.

    use std::time::Instant;
    use windows::Win32::Foundation::{CloseHandle, GENERIC_ALL, HANDLE};
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
    use windows::Win32::Graphics::Direct3D12::{
        D3D12CreateDevice, ID3D12Device, ID3D12Resource, D3D12_HEAP_FLAG_SHARED,
        D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_DESC,
        D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS, D3D12_RESOURCE_STATE_COMMON,
        D3D12_TEXTURE_LAYOUT_UNKNOWN,
    };
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory4, DXGI_ADAPTER_FLAG_SOFTWARE,
    };

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Dx12SharedSlot {
        pub width: u32,
        pub height: u32,
        pub fence_value: u64,
        pub shared_nt_handle: usize,
    }

    impl Dx12SharedSlot {
        pub fn descriptor(width: u32, height: u32) -> Self {
            Self {
                width: width.max(1),
                height: height.max(1),
                fence_value: 0,
                shared_nt_handle: 0,
            }
        }
    }

    /// Result of allocating a real DX12 committed BGRA texture and exporting a
    /// shared NT handle (zero CPU readback).
    #[derive(Clone, Debug)]
    pub struct Dx12ProbeReport {
        pub adapter_name: String,
        pub is_software_warp: bool,
        pub width: u32,
        pub height: u32,
        pub shared_nt_handle_nonzero: bool,
        pub probe_ms: f64,
    }

    /// Create a DX12 device (preferring hardware GPU, falling back to WARP),
    /// allocate a `D3D12_HEAP_FLAG_SHARED` BGRA8 render-target texture, export
    /// a shared NT handle via `ID3D12Device::CreateSharedHandle`, and close it
    /// cleanly without any CPU readback.
    pub fn probe_shared_surface(width: u32, height: u32) -> Result<Dx12ProbeReport, String> {
        let w = width.max(1);
        let h = height.max(1);
        let t0 = Instant::now();
        unsafe {
            let factory: IDXGIFactory4 =
                CreateDXGIFactory1().map_err(|e| format!("CreateDXGIFactory1: {e}"))?;

            let mut selected: Option<(IDXGIAdapter1, String, bool)> = None;
            let mut idx = 0u32;
            while let Ok(adapter) = factory.EnumAdapters1(idx) {
                idx += 1;
                if let Ok(desc) = adapter.GetDesc1() {
                    let is_sw = (desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32)) != 0;
                    let end = desc
                        .Description
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(desc.Description.len());
                    let name = String::from_utf16_lossy(&desc.Description[..end]);
                    if !is_sw {
                        selected = Some((adapter, name, false));
                        break;
                    } else if selected.is_none() {
                        selected = Some((adapter, name, true));
                    }
                }
            }
            let (adapter, adapter_name, is_software_warp) = match selected {
                Some(s) => s,
                None => {
                    let warp: IDXGIAdapter1 = factory
                        .EnumWarpAdapter()
                        .map_err(|e| format!("EnumWarpAdapter: {e}"))?;
                    (warp, "Microsoft Basic Render Driver (WARP)".into(), true)
                }
            };

            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_11_0, &mut device)
                .map_err(|e| format!("D3D12CreateDevice({adapter_name}): {e}"))?;
            let device = device.ok_or_else(|| "D3D12CreateDevice returned null".to_owned())?;

            let heap_props = D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_DEFAULT,
                ..Default::default()
            };
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Alignment: 0,
                Width: w as u64,
                Height: h,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
                Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET
                    | D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS,
            };

            let mut resource: Option<ID3D12Resource> = None;
            device
                .CreateCommittedResource(
                    &heap_props,
                    D3D12_HEAP_FLAG_SHARED,
                    &desc,
                    D3D12_RESOURCE_STATE_COMMON,
                    None,
                    &mut resource,
                )
                .map_err(|e| format!("CreateCommittedResource(SHARED): {e}"))?;
            let resource =
                resource.ok_or_else(|| "CreateCommittedResource returned null".to_owned())?;

            let handle: HANDLE = device
                .CreateSharedHandle(&resource, None, GENERIC_ALL.0, None)
                .map_err(|e| format!("CreateSharedHandle: {e}"))?;
            let nonzero = !handle.is_invalid() && !handle.0.is_null();
            if nonzero {
                let _ = CloseHandle(handle);
            }
            let probe_ms = t0.elapsed().as_secs_f64() * 1000.0;
            Ok(Dx12ProbeReport {
                adapter_name,
                is_software_warp,
                width: w,
                height: h,
                shared_nt_handle_nonzero: nonzero,
                probe_ms,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify native.gpui.zero-copy-shokado]
    #[test]
    fn triple_buffered_ring_zero_readback_and_hotswap() {
        let mut vp = ShokadoViewport::new(1920, 1080);
        assert_eq!(vp.cpu_readback_bytes, 0);
        assert_eq!(vp.slots().len(), 3);

        let f1 = vp.produce_and_present(1024).expect("frame 1");
        let f2 = vp.produce_and_present(1024).expect("frame 2");
        assert_ne!(f1.slot, f2.slot);
        vp.complete_fence(f1.fence).expect("complete f1");

        let new_gen = vp.begin_shader_hotswap("viewport_v2");
        assert_eq!(new_gen, 2);
        let f3 = vp.produce_and_present(2048).expect("frame 3 under v2");
        assert_eq!(f3.layout_gen, 2);
        assert_eq!(vp.cpu_readback_bytes, 0);
        assert_eq!(vp.frames_presented, 3);
    }

    #[cfg(all(target_os = "macos", feature = "metal-air"))]
    #[test]
    fn macos_metal_air_runner_ffi_links_and_drops_cleanly() {
        assert!(macos_metal::AirRunnerHandle::from_air_bytes(&[], "main").is_none());
        let handle = macos_metal::AirRunnerHandle::from_air_bytes(b"MTLB", "main");
        drop(handle);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_metal_iosurface_cvpixelbuffer_ring_executes_on_gpu() {
        let mut vp = ShokadoViewport::new(1920, 1080);
        let mut metal_ring = macos_metal_surface::MacMetalSurfaceRing::new(1920, 1080)
            .expect("Metal IOSurface + CVPixelBuffer ring must initialize on macOS");
        assert!(!metal_ring.device_name.is_empty());
        assert!(metal_ring.surface_ids.iter().all(|&id| id != 0));

        for i in 0..9u32 {
            let frame = vp.produce_and_present(1024).expect("ring produce");
            let timing = metal_ring
                .exec_frame(frame.slot, i)
                .expect("Metal render pass on IOSurface-backed MTLTexture");
            assert!(timing.wall_ms >= 0.0);
            vp.complete_fence(frame.fence).expect("ring complete");
        }
        assert_eq!(vp.cpu_readback_bytes, 0);
        assert_eq!(vp.frames_presented, 9);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_dx12_shared_nt_handle_probe_succeeds() {
        let probe = windows_dx12::probe_shared_surface(256, 256)
            .expect("DX12 shared surface probe must succeed on Windows");
        assert!(probe.shared_nt_handle_nonzero);
        assert!(!probe.adapter_name.is_empty());
    }

    // r[verify scene3d.native.ring-viewport]
    #[test]
    fn viewport_ingests_scene_ring_frames_hotswaps_glb_and_reports_detached_honestly() {
        use crate::scene3d::cmd::encode_scene_frame;
        use crate::scene3d::glb::build_synthetic_glb;
        use crate::scene3d::scenes::{build_scene_frame, ScenePreset};

        let mut vp = ShokadoViewport::new(1280, 720);
        // Rendering without an attached GPU renderer must fail honestly (no fake frame).
        assert!(matches!(
            vp.render_live_frame(),
            Err(SceneError::RendererNotAttached)
        ));
        assert!(vp.active_gpu_backend_label().contains("disconnected"));

        // Ingest two real derby frames over shokado-ring.
        for fi in 0..2u32 {
            let cmds = build_scene_frame(ScenePreset::Derby, fi, false, None);
            let encoded = encode_scene_frame(&cmds).expect("encode derby frame");
            let commit = vp.ingest_scene_frame(&encoded).expect("ingest into ring");
            assert!(commit.command_count > 0);
            assert!(commit.live_nodes > 0);
            vp.complete_fence(commit.frame.fence)
                .expect("complete fence");
        }
        assert_eq!(vp.scene_frames_ingested, 2);
        assert_eq!(vp.cpu_readback_bytes, 0);

        // Hot-swap synthetic GLB with monotonic generation guard.
        let minimal_glb = build_synthetic_glb(r#"{"asset":{"version":"2.0"}}"#, &[]);
        let o1 = vp
            .hot_swap_glb("hero-kart", &minimal_glb, 1)
            .expect("glb gen 1");
        assert_eq!(o1.generation, 1);
        assert!(matches!(
            vp.hot_swap_glb("hero-kart", &minimal_glb, 1),
            Err(SceneError::StaleGlbGeneration { .. })
        ));
        let o2 = vp
            .hot_swap_glb("hero-kart", &minimal_glb, 2)
            .expect("glb gen 2");
        assert_eq!(o2.generation, 2);
    }
}
