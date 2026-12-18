//! Spike: one triangle through wgpu, same code in a Windows window and a browser canvas.
//! Throwaway code.

use std::sync::Arc;

use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

const SHADER: &str = r#"
struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec3<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> Out {
    var p = array<vec2<f32>, 3>(vec2(0.0, 0.6), vec2(-0.6, -0.6), vec2(0.6, -0.6));
    var c = array<vec3<f32>, 3>(vec3(1.0, 0.2, 0.2), vec3(0.2, 1.0, 0.2), vec3(0.2, 0.4, 1.0));
    var o: Out;
    o.pos = vec4(p[i], 0.0, 1.0);
    o.color = c[i];
    return o;
}

@fragment
fn fs_main(v: Out) -> @location(0) vec4<f32> {
    return vec4(v.color, 1.0);
}
"#;

struct Gfx {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
}

impl Gfx {
    async fn new(window: Arc<Window>) -> Gfx {
        let instance = wgpu::Instance::default();
        let surface = instance.create_surface(window.clone()).expect("surface");
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .expect("adapter");
        let info = adapter.get_info();
        report(&format!("adapter: {} / backend {:?}", info.name, info.backend));

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .expect("device");

        let size = window.inner_size();
        let config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .expect("surface config");
        surface.configure(&device, &config);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(config.format.into())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        Gfx { window, surface, device, queue, config, pipeline }
    }

    fn resize(&mut self, w: u32, h: u32) {
        if w == 0 || h == 0 {
            return;
        }
        self.config.width = w;
        self.config.height = h;
        self.surface.configure(&self.device, &self.config);
    }

    fn draw(&mut self) {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            _ => {
                self.surface.configure(&self.device, &self.config);
                return;
            }
        };
        let view = frame.texture.create_view(&Default::default());
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.05, g: 0.06, b: 0.09, a: 1.0 }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([enc.finish()]);
        self.queue.present(frame);
    }
}

struct App {
    proxy: EventLoopProxy<Gfx>,
    gfx: Option<Gfx>,
}

impl ApplicationHandler<Gfx> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        #[allow(unused_mut)]
        let mut attrs = Window::default_attributes().with_title("PlaceWright spike: triangle");
        #[cfg(target_arch = "wasm32")]
        {
            use wasm_bindgen::JsCast;
            use winit::platform::web::WindowAttributesExtWebSys;
            let canvas = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.get_element_by_id("canvas"))
                .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok())
                .expect("canvas element");
            attrs = attrs.with_canvas(Some(canvas));
        }
        let window = Arc::new(el.create_window(attrs).expect("window"));

        // Device setup is async. Natively we block; in the browser we cannot, so the
        // result comes back through the event loop either way.
        let proxy = self.proxy.clone();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = proxy.send_event(pollster::block_on(Gfx::new(window)));
        }
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(async move {
            let _ = proxy.send_event(Gfx::new(window).await);
        });
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, gfx: Gfx) {
        gfx.window.request_redraw();
        self.gfx = Some(gfx);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(gfx) = self.gfx.as_mut() else { return };
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(s) => {
                gfx.resize(s.width, s.height);
                gfx.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                gfx.draw();
                if std::env::var_os("SPIKE_EXIT_AFTER_FRAME").is_some() {
                    report("frame presented");
                    el.exit();
                }
            }
            _ => {}
        }
    }
}

fn report(msg: &str) {
    #[cfg(not(target_arch = "wasm32"))]
    println!("{msg}");
    #[cfg(target_arch = "wasm32")]
    web_sys::console::log_1(&msg.into());
}

pub fn run() {
    let event_loop = EventLoop::<Gfx>::with_user_event().build().expect("event loop");
    let app = App { proxy: event_loop.create_proxy(), gfx: None };

    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut app = app;
        event_loop.run_app(&mut app).expect("run");
    }
    #[cfg(target_arch = "wasm32")]
    {
        use winit::platform::web::EventLoopExtWebSys;
        event_loop.spawn_app(app);
    }
}

#[cfg(all(target_arch = "wasm32", not(feature = "luau")))]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn web_start() {
    console_error_panic_hook::set_once();
    run();
}

/// With Luau linked in, the page starts the module itself: it must hand the WASI shim
/// the module memory before the C runtime initialises.
#[cfg(all(target_arch = "wasm32", feature = "luau"))]
mod with_luau {
    use std::alloc::{GlobalAlloc, Layout};
    use std::ffi::c_void;
    use wasm_bindgen::prelude::*;

    struct LibcAllocator;

    extern "C" {
        fn posix_memalign(ptr: *mut *mut c_void, align: usize, size: usize) -> i32;
        fn free(ptr: *mut c_void);
        fn __wasm_call_ctors();
    }

    unsafe impl GlobalAlloc for LibcAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let mut ptr = std::ptr::null_mut();
            let align = layout.align().max(std::mem::size_of::<usize>());
            if posix_memalign(&mut ptr, align, layout.size()) != 0 {
                return std::ptr::null_mut();
            }
            ptr.cast()
        }
        unsafe fn dealloc(&self, ptr: *mut u8, _: Layout) {
            free(ptr.cast())
        }
    }

    #[global_allocator]
    static ALLOCATOR: LibcAllocator = LibcAllocator;

    #[wasm_bindgen]
    pub fn boot() {
        unsafe { __wasm_call_ctors() };
        console_error_panic_hook::set_once();
        let lua = mlua::Lua::new();
        let answer: String = lua
            .load("local t = 0 for i = 1, 10 do t += i end return `Luau says {t} from {_VERSION}`")
            .eval()
            .unwrap_or_else(|e| format!("luau error: {e}"));
        super::report(&answer);
        super::run();
    }
}
