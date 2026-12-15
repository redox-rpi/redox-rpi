//! wgpu-probe (#1215): what wgpu finds on this machine, without a window.
//!
//! Prints every OpenGL adapter with its name, driver, limits and features,
//! then draws a red triangle over blue into a 64x64 texture, reads the
//! pixels back and checks them.
//!
//!   wgpu-probe [-v]      -v: wgpu's own log, too
//!
//! Prints "wgpu-probe: PASS: ..." or "wgpu-probe: FAIL: ..." and exits 0 or 1.

use std::process::ExitCode;
use std::time::Instant;

const SIZE: u32 = 64;
/// 64 pixels of 4 bytes: the 256 byte alignment wgpu asks of a row.
const ROW: u32 = SIZE * 4;

// The long edge lies half a pixel beyond the pixel centres of the diagonal,
// as in tools/gles-probe, so every renderer has to draw the same pixels.
const SHADER: &str = "
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    var p = array<vec2f, 3>(vec2f(-1.0, -1.0), vec2f(1.015625, -1.0), vec2f(-1.0, 1.015625));
    return vec4f(p[i], 0.0, 1.0);
}
@fragment fn fs() -> @location(0) vec4f { return vec4f(1.0, 0.0, 0.0, 1.0); }
";

struct Stderr;

impl log::Log for Stderr {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, r: &log::Record) {
        eprintln!("[{} {}] {}", r.level(), r.target(), r.args());
    }
    fn flush(&self) {}
}

fn main() -> ExitCode {
    let verbose = std::env::args().any(|a| a == "-v");
    let _ = log::set_logger(&Stderr);
    log::set_max_level(if verbose { log::LevelFilter::Debug } else { log::LevelFilter::Warn });
    match pollster::block_on(run()) {
        Ok(text) => {
            println!("wgpu-probe: PASS: {text}");
            ExitCode::SUCCESS
        }
        Err(text) => {
            println!("wgpu-probe: FAIL: {text}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<String, String> {
    let start = Instant::now();
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: wgpu::Backends::GL,
        ..Default::default()
    });
    let adapters = instance.enumerate_adapters(wgpu::Backends::GL).await;
    println!("wgpu-probe: {} adapter(s) in {} ms", adapters.len(), start.elapsed().as_millis());
    for adapter in &adapters {
        describe(adapter);
    }
    let adapter = adapters.first().ok_or("no adapter")?;
    let pixels = draw(adapter).await?;
    check(&pixels)?;
    Ok(format!("{}, triangle as expected", adapter.get_info().name))
}

fn describe(adapter: &wgpu::Adapter) {
    let info = adapter.get_info();
    println!("  name     {}", info.name);
    println!("  backend  {:?}, {:?}", info.backend, info.device_type);
    println!("  driver   {} {}", info.driver, info.driver_info);
    let l = adapter.limits();
    for (name, value) in [
        ("max_texture_dimension_2d", u64::from(l.max_texture_dimension_2d)),
        ("max_texture_array_layers", l.max_texture_array_layers.into()),
        ("max_bind_groups", l.max_bind_groups.into()),
        ("max_sampled_textures_per_shader_stage", l.max_sampled_textures_per_shader_stage.into()),
        ("max_samplers_per_shader_stage", l.max_samplers_per_shader_stage.into()),
        ("max_uniform_buffers_per_shader_stage", l.max_uniform_buffers_per_shader_stage.into()),
        ("max_uniform_buffer_binding_size", l.max_uniform_buffer_binding_size.into()),
        ("max_storage_buffers_per_shader_stage", l.max_storage_buffers_per_shader_stage.into()),
        ("max_vertex_buffers", l.max_vertex_buffers.into()),
        ("max_vertex_attributes", l.max_vertex_attributes.into()),
        ("max_vertex_buffer_array_stride", l.max_vertex_buffer_array_stride.into()),
        ("max_color_attachments", l.max_color_attachments.into()),
        ("max_buffer_size", l.max_buffer_size),
        ("max_compute_workgroups_per_dimension", l.max_compute_workgroups_per_dimension.into()),
    ] {
        println!("  {name} {value}");
    }
    // What iced's wgpu renderer asks for: the limits of WebGL 2.
    let needed = wgpu::Limits::downlevel_webgl2_defaults();
    let mut missing = Vec::new();
    needed.check_limits_with_fail_fn(&l, false, |name, want, have| {
        missing.push(format!("{name} {have}, needed {want}"));
    });
    println!("  WebGL 2 limits: {}", if missing.is_empty() { "all met".into() } else { missing.join("; ") });
    println!("  features {:?}", adapter.features());
    println!("  downlevel {:?}", adapter.get_downlevel_capabilities().flags);
    let formats = [wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Rgba8UnormSrgb, wgpu::TextureFormat::Bgra8Unorm];
    for format in formats {
        println!("  {format:?}: {:?}", adapter.get_texture_format_features(format).allowed_usages);
    }
}

async fn draw(adapter: &wgpu::Adapter) -> Result<Vec<u8>, String> {
    let start = Instant::now();
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await
        .map_err(|e| format!("request_device: {e}"))?;
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: None,
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: None,
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    let size = wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(ROW * SIZE),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLUE),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipeline);
        pass.draw(0..3, 0..1);
    }
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(ROW), rows_per_image: None },
        },
        size,
    );
    queue.submit([encoder.finish()]);
    let (done, result) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = done.send(r);
    });
    device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| format!("poll: {e}"))?;
    if let Some(e) = scope.pop().await {
        return Err(format!("wgpu: {e}"));
    }
    result.recv().map_err(|e| e.to_string())?.map_err(|e| format!("map: {e}"))?;
    let pixels = buffer.slice(..).get_mapped_range().to_vec();
    println!("wgpu-probe: device, shader, triangle and read back in {} ms", start.elapsed().as_millis());
    Ok(pixels)
}

/// Red on and below the diagonal, blue above. Row 0 is the top.
fn check(pixels: &[u8]) -> Result<(), String> {
    let mut wrong = 0;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let i = ((y * SIZE + x) * 4) as usize;
            let want: [u8; 4] = if x <= y { [255, 0, 0, 255] } else { [0, 0, 255, 255] };
            if pixels[i..i + 4] != want {
                if wrong == 0 {
                    println!("wgpu-probe: pixel {x},{y} is {:?}, expected {want:?}", &pixels[i..i + 4]);
                }
                wrong += 1;
            }
        }
    }
    if wrong == 0 { Ok(()) } else { Err(format!("{wrong} of {} pixels are wrong", SIZE * SIZE)) }
}
