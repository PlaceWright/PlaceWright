//! Making a slow pipeline ready in a browser without stopping the page.
//!
//! A browser makes a pipeline in its graphics process. `wgpu` asks for one with
//! `createRenderPipeline`, which returns at once, but the graphics process then works
//! through the shader before anything else, and on Windows its compiler takes seconds
//! over the block shader: no frame is shown and the page does not move meanwhile.
//! `createRenderPipelineAsync` compiles on another thread. The browser keeps what it
//! compiled under the shader's text and the pipeline's layout, so once the same
//! pipeline has been made that way, `wgpu`'s own is made from it at once. The layout
//! must be written out as `wgpu`'s is: one the browser works out from the shader
//! compiles the shader differently, and nothing is kept for `wgpu`'s.

use std::cell::Cell;
use std::rc::Rc;

use js_sys::{Function, Object, Promise, Reflect, JSON};
use wasm_bindgen::{JsCast, JsValue};

/// Starts compiling the pipeline `descriptor` describes, whose shader is `code` and
/// whose layout's bind groups have these entries. The cell turns true once it is done
/// or has failed;
/// `wgpu` then makes the real pipeline and reports any fault itself. `None` if the
/// device is not the browser's or the descriptor holds something not written out
/// here: the real pipeline is then made at once.
pub(crate) fn start(
    device: &wgpu::Device,
    code: &str,
    descriptor: &wgpu::RenderPipelineDescriptor<'_>,
    groups: &[&[wgpu::BindGroupLayoutEntry]],
) -> Option<Rc<Cell<bool>>> {
    let device: &JsValue = device.as_webgpu()?.as_ref();
    let descriptor: Object = JSON::parse(&written(descriptor)?).ok()?.dyn_into().ok()?;
    let call = |target: &JsValue, method: &str, argument: &JsValue| -> Option<JsValue> {
        let method: Function = Reflect::get(target, &method.into()).ok()?.dyn_into().ok()?;
        method.call1(target, argument).ok()
    };
    let module_descriptor = Object::new();
    Reflect::set(&module_descriptor, &"code".into(), &code.into()).ok()?;
    let module = call(device, "createShaderModule", &module_descriptor)?;
    let layouts = js_sys::Array::new();
    for entries in groups {
        let entries = JSON::parse(&format!(r#"{{"entries":[{}]}}"#, group(entries)?)).ok()?;
        layouts.push(&call(device, "createBindGroupLayout", &entries)?);
    }
    let layout = Object::new();
    Reflect::set(&layout, &"bindGroupLayouts".into(), &layouts).ok()?;
    let layout = call(device, "createPipelineLayout", &layout)?;
    Reflect::set(&descriptor, &"layout".into(), &layout).ok()?;
    for stage in ["vertex", "fragment"] {
        let stage = Reflect::get(&descriptor, &stage.into()).ok()?;
        Reflect::set(&stage, &"module".into(), &module).ok()?;
    }
    let made: Promise = call(device, "createRenderPipelineAsync", &descriptor)?
        .dyn_into()
        .ok()?;
    let done = Rc::new(Cell::new(false));
    let flag = done.clone();
    wasm_bindgen_futures::spawn_local(async move {
        // A failure is reported when `wgpu` makes the real pipeline.
        let _ = wasm_bindgen_futures::JsFuture::from(made).await;
        flag.set(true);
    });
    Some(done)
}

/// A bind group layout's entries as WebGPU's JSON.
fn group(entries: &[wgpu::BindGroupLayoutEntry]) -> Option<String> {
    let mut written = Vec::new();
    for entry in entries {
        if entry.count.is_some() {
            return None;
        }
        let kind = match entry.ty {
            wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            } => r#""buffer":{"type":"uniform"}"#.to_owned(),
            wgpu::BindingType::Sampler(kind) => format!(
                r#""sampler":{{"type":"{}"}}"#,
                match kind {
                    wgpu::SamplerBindingType::Filtering => "filtering",
                    wgpu::SamplerBindingType::NonFiltering => "non-filtering",
                    wgpu::SamplerBindingType::Comparison => "comparison",
                }
            ),
            wgpu::BindingType::Texture {
                sample_type,
                view_dimension,
                multisampled,
            } => format!(
                r#""texture":{{"sampleType":"{}","viewDimension":"{}","multisampled":{multisampled}}}"#,
                match sample_type {
                    wgpu::TextureSampleType::Float { filterable: true } => "float",
                    wgpu::TextureSampleType::Float { filterable: false } => "unfilterable-float",
                    wgpu::TextureSampleType::Depth => "depth",
                    wgpu::TextureSampleType::Sint => "sint",
                    wgpu::TextureSampleType::Uint => "uint",
                },
                match view_dimension {
                    wgpu::TextureViewDimension::D1 => "1d",
                    wgpu::TextureViewDimension::D2 => "2d",
                    wgpu::TextureViewDimension::D2Array => "2d-array",
                    wgpu::TextureViewDimension::Cube => "cube",
                    wgpu::TextureViewDimension::CubeArray => "cube-array",
                    wgpu::TextureViewDimension::D3 => "3d",
                }
            ),
            _ => return None,
        };
        written.push(format!(
            r#"{{"binding":{},"visibility":{},{kind}}}"#,
            entry.binding,
            stages(entry.visibility)
        ));
    }
    Some(written.join(","))
}

/// Shader stages as WebGPU's `GPUShaderStage` flags.
fn stages(stages: wgpu::ShaderStages) -> u32 {
    [
        (wgpu::ShaderStages::VERTEX, 1),
        (wgpu::ShaderStages::FRAGMENT, 2),
        (wgpu::ShaderStages::COMPUTE, 4),
    ]
    .into_iter()
    .filter(|(stage, _)| stages.contains(*stage))
    .map(|(_, flag)| flag)
    .sum()
}

/// The descriptor as WebGPU's JSON, without its modules and its layout.
fn written(descriptor: &wgpu::RenderPipelineDescriptor<'_>) -> Option<String> {
    let fragment = descriptor.fragment.as_ref()?;
    let mut buffers = Vec::new();
    for buffer in descriptor.vertex.buffers {
        let buffer = buffer.as_ref()?;
        let mut attributes = Vec::new();
        for attribute in buffer.attributes {
            attributes.push(format!(
                r#"{{"shaderLocation":{},"offset":{},"format":"{}"}}"#,
                attribute.shader_location,
                attribute.offset,
                vertex_format(attribute.format)?
            ));
        }
        let step = match buffer.step_mode {
            wgpu::VertexStepMode::Vertex => "vertex",
            wgpu::VertexStepMode::Instance => "instance",
        };
        buffers.push(format!(
            r#"{{"arrayStride":{},"stepMode":"{step}","attributes":[{}]}}"#,
            buffer.array_stride,
            attributes.join(",")
        ));
    }
    let primitive = &descriptor.primitive;
    if primitive.topology != wgpu::PrimitiveTopology::TriangleList
        || primitive.front_face != wgpu::FrontFace::Ccw
    {
        return None;
    }
    let cull = match primitive.cull_mode {
        None => "none",
        Some(wgpu::Face::Back) => "back",
        Some(wgpu::Face::Front) => "front",
    };
    let depth = match &descriptor.depth_stencil {
        Some(depth) => format!(
            r#","depthStencil":{{"format":"{}","depthWriteEnabled":{},"depthCompare":"{}"}}"#,
            texture_format(depth.format)?,
            depth.depth_write_enabled?,
            compare(depth.depth_compare?)
        ),
        None => String::new(),
    };
    let mut targets = Vec::new();
    for target in fragment.targets {
        let target = target.as_ref()?;
        let blend = match target.blend {
            Some(blend) => format!(
                r#","blend":{{"color":{},"alpha":{}}}"#,
                component(blend.color)?,
                component(blend.alpha)?
            ),
            None => String::new(),
        };
        targets.push(format!(
            r#"{{"format":"{}","writeMask":{}{blend}}}"#,
            texture_format(target.format)?,
            target.write_mask.bits()
        ));
    }
    Some(format!(
        r#"{{"label":"{} warm-up",
        "vertex":{{"entryPoint":"{}","buffers":[{}]}},
        "primitive":{{"topology":"triangle-list","cullMode":"{cull}"}}{depth},
        "multisample":{{"count":{},"alphaToCoverageEnabled":{}}},
        "fragment":{{"entryPoint":"{}","targets":[{}]}}}}"#,
        descriptor.label.unwrap_or("pipeline"),
        descriptor.vertex.entry_point?,
        buffers.join(","),
        descriptor.multisample.count,
        descriptor.multisample.alpha_to_coverage_enabled,
        fragment.entry_point?,
        targets.join(",")
    ))
}

fn component(blend: wgpu::BlendComponent) -> Option<String> {
    let operation = match blend.operation {
        wgpu::BlendOperation::Add => "add",
        _ => return None,
    };
    Some(format!(
        r#"{{"srcFactor":"{}","dstFactor":"{}","operation":"{operation}"}}"#,
        factor(blend.src_factor)?,
        factor(blend.dst_factor)?
    ))
}

fn factor(factor: wgpu::BlendFactor) -> Option<&'static str> {
    Some(match factor {
        wgpu::BlendFactor::Zero => "zero",
        wgpu::BlendFactor::One => "one",
        wgpu::BlendFactor::SrcAlpha => "src-alpha",
        wgpu::BlendFactor::OneMinusSrcAlpha => "one-minus-src-alpha",
        _ => return None,
    })
}

fn compare(compare: wgpu::CompareFunction) -> &'static str {
    match compare {
        wgpu::CompareFunction::Never => "never",
        wgpu::CompareFunction::Less => "less",
        wgpu::CompareFunction::Equal => "equal",
        wgpu::CompareFunction::LessEqual => "less-equal",
        wgpu::CompareFunction::Greater => "greater",
        wgpu::CompareFunction::NotEqual => "not-equal",
        wgpu::CompareFunction::GreaterEqual => "greater-equal",
        wgpu::CompareFunction::Always => "always",
    }
}

/// A texture format's name in WebGPU, for the ones the renderer draws to.
fn texture_format(format: wgpu::TextureFormat) -> Option<&'static str> {
    Some(match format {
        wgpu::TextureFormat::Bgra8Unorm => "bgra8unorm",
        wgpu::TextureFormat::Bgra8UnormSrgb => "bgra8unorm-srgb",
        wgpu::TextureFormat::Rgba8Unorm => "rgba8unorm",
        wgpu::TextureFormat::Rgba8UnormSrgb => "rgba8unorm-srgb",
        wgpu::TextureFormat::Rgba16Float => "rgba16float",
        wgpu::TextureFormat::Depth32Float => "depth32float",
        _ => return None,
    })
}

/// A vertex format's name in WebGPU, for the ones blocks and custom meshes use.
fn vertex_format(format: wgpu::VertexFormat) -> Option<&'static str> {
    Some(match format {
        wgpu::VertexFormat::Float32x2 => "float32x2",
        wgpu::VertexFormat::Float32x3 => "float32x3",
        wgpu::VertexFormat::Float32x4 => "float32x4",
        wgpu::VertexFormat::Snorm16x4 => "snorm16x4",
        wgpu::VertexFormat::Unorm8x4 => "unorm8x4",
        _ => return None,
    })
}
