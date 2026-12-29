//! Draws egui's triangles with Direct3D 11.
use egui::epaint::{ClippedPrimitive, Primitive, Vertex};
use egui::{Color32, ImageData, TextureId, TexturesDelta};
use std::collections::HashMap;
use windows::core::{s, Result};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;

/// Direct3D fills these in through an out-parameter; success always sets it.
fn made<T>(v: Option<T>) -> T {
    v.expect("Direct3D reported success without a result")
}

/// A texture's pixels, kept so it can be made again after the graphics driver restarts: egui sends
/// each one only once.
struct Picture {
    size: [usize; 2],
    pixels: Vec<Color32>,
}

/// Every texture egui has sent. Outlives the graphics device.
#[derive(Default)]
pub struct Pictures(HashMap<TextureId, Picture>);

pub struct Renderer {
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    layout: ID3D11InputLayout,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    raster: ID3D11RasterizerState,
    sampler: ID3D11SamplerState,
    blend: ID3D11BlendState,
    screen: ID3D11Buffer,
    vertices: Growing,
    indices: Growing,
    textures: HashMap<TextureId, (ID3D11Texture2D, ID3D11ShaderResourceView)>,
}

/// A buffer rewritten every frame, made again only when a frame needs a bigger one.
struct Growing {
    buffer: Option<ID3D11Buffer>,
    bytes: usize,
    bind: D3D11_BIND_FLAG,
}

impl Growing {
    fn new(bind: D3D11_BIND_FLAG) -> Self {
        Self { buffer: None, bytes: 0, bind }
    }

    /// Room for `bytes`, filled by `fill` with a pointer to them.
    fn write(
        &mut self,
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        bytes: usize,
        fill: impl FnOnce(*mut u8),
    ) -> Result<ID3D11Buffer> {
        if self.buffer.is_none() || self.bytes < bytes {
            let room = bytes.next_power_of_two().max(64 * 1024);
            self.buffer = Some(dynamic_buffer(device, room, self.bind)?);
            self.bytes = room;
        }
        let b = made(self.buffer.clone());
        overwrite(ctx, &b, fill)?;
        Ok(b)
    }
}

fn dynamic_buffer(device: &ID3D11Device, bytes: usize, bind: D3D11_BIND_FLAG) -> Result<ID3D11Buffer> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: bytes as u32,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: bind.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        ..Default::default()
    };
    let mut b = None;
    // SAFETY: a valid description and out-pointer.
    unsafe { device.CreateBuffer(&desc, None, Some(&mut b)) }?;
    Ok(made(b))
}

fn overwrite(ctx: &ID3D11DeviceContext, b: &ID3D11Buffer, fill: impl FnOnce(*mut u8)) -> Result<()> {
    let mut m = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: a dynamic buffer; the pointer is used only until Unmap. Callers write within its size.
    unsafe {
        ctx.Map(b, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut m))?;
        fill(m.pData.cast());
        ctx.Unmap(b, 0);
    }
    Ok(())
}

impl Renderer {
    pub fn new(device: &ID3D11Device, ctx: &ID3D11DeviceContext) -> Result<Self> {
        const VS: &[u8] = include_bytes!("vs.bin");
        const PS: &[u8] = include_bytes!("ps.bin");
        let field = |name, format, offset| D3D11_INPUT_ELEMENT_DESC {
            SemanticName: name,
            Format: format,
            AlignedByteOffset: offset as u32,
            InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
            ..Default::default()
        };
        let fields = [
            field(s!("POSITION"), DXGI_FORMAT_R32G32_FLOAT, std::mem::offset_of!(Vertex, pos)),
            field(s!("TEXCOORD"), DXGI_FORMAT_R32G32_FLOAT, std::mem::offset_of!(Vertex, uv)),
            field(s!("COLOR"), DXGI_FORMAT_R8G8B8A8_UNORM, std::mem::offset_of!(Vertex, color)),
        ];
        let raster_desc = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            CullMode: D3D11_CULL_NONE,
            ScissorEnable: true.into(),
            ..Default::default()
        };
        let sampler_desc = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            ..Default::default()
        };
        // Premultiplied colours over what's there, transparency included: the compositor needs it.
        let mut blend_desc = D3D11_BLEND_DESC::default();
        blend_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            SrcBlend: D3D11_BLEND_ONE,
            DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_ONE,
            DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };
        let (mut layout, mut vs, mut ps, mut raster, mut sampler, mut blend) = (None, None, None, None, None, None);
        // SAFETY: descriptions and out-pointers that live through each call.
        unsafe {
            device.CreateInputLayout(&fields, VS, Some(&mut layout))?;
            device.CreateVertexShader(VS, None, Some(&mut vs))?;
            device.CreatePixelShader(PS, None, Some(&mut ps))?;
            device.CreateRasterizerState(&raster_desc, Some(&mut raster))?;
            device.CreateSamplerState(&sampler_desc, Some(&mut sampler))?;
            device.CreateBlendState(&blend_desc, Some(&mut blend))?;
        }
        Ok(Self {
            device: device.clone(),
            ctx: ctx.clone(),
            layout: made(layout),
            vs: made(vs),
            ps: made(ps),
            raster: made(raster),
            sampler: made(sampler),
            blend: made(blend),
            screen: dynamic_buffer(device, 16, D3D11_BIND_CONSTANT_BUFFER)?,
            vertices: Growing::new(D3D11_BIND_VERTEX_BUFFER),
            indices: Growing::new(D3D11_BIND_INDEX_BUFFER),
            textures: HashMap::new(),
        })
    }

    /// Draws one frame onto `target`, `size` pixels big, after clearing it to fully transparent.
    pub fn draw(
        &mut self,
        target: &ID3D11RenderTargetView,
        size: [u32; 2],
        points: f32,
        meshes: &[ClippedPrimitive],
        pictures: &Pictures,
    ) -> Result<()> {
        // SAFETY: plain state calls with objects of this device.
        unsafe { self.ctx.ClearRenderTargetView(target, &[0.0; 4]) };
        let meshes: Vec<_> = meshes
            .iter()
            .filter_map(|m| match &m.primitive {
                Primitive::Mesh(mesh) if !mesh.indices.is_empty() => Some((m.clip_rect, mesh)),
                _ => None,
            })
            .collect();
        if meshes.is_empty() {
            return Ok(());
        }
        // After a driver restart the new device has none of the textures yet.
        for (_, m) in &meshes {
            if let (false, Some(p)) = (self.textures.contains_key(&m.texture_id), pictures.0.get(&m.texture_id)) {
                self.upload(m.texture_id, p)?;
            }
        }
        // All meshes share one vertex and one index buffer, written once.
        let vertices: usize = meshes.iter().map(|(_, m)| m.vertices.len()).sum();
        let indices: usize = meshes.iter().map(|(_, m)| m.indices.len()).sum();
        let vb = self.vertices.write(&self.device, &self.ctx, vertices * size_of::<Vertex>(), |to| {
            let mut to = to.cast::<Vertex>();
            for (_, m) in &meshes {
                // SAFETY: the buffer has room for every mesh's vertices, one after the other.
                unsafe {
                    to.copy_from_nonoverlapping(m.vertices.as_ptr(), m.vertices.len());
                    to = to.add(m.vertices.len());
                }
            }
        })?;
        let ib = self.indices.write(&self.device, &self.ctx, indices * size_of::<u32>(), |to| {
            let mut to = to.cast::<u32>();
            for (_, m) in &meshes {
                // SAFETY: as above, for the indices.
                unsafe {
                    to.copy_from_nonoverlapping(m.indices.as_ptr(), m.indices.len());
                    to = to.add(m.indices.len());
                }
            }
        })?;
        let screen = [size[0] as f32 / points, size[1] as f32 / points, 0.0, 0.0];
        // SAFETY: the buffer is 16 bytes, the size of `screen`.
        overwrite(&self.ctx, &self.screen, |to| unsafe { to.cast::<[f32; 4]>().write_unaligned(screen) })?;
        let view =
            D3D11_VIEWPORT { Width: size[0] as f32, Height: size[1] as f32, MaxDepth: 1.0, ..Default::default() };
        // SAFETY: objects of this device, and arrays that live through each call.
        unsafe {
            let c = &self.ctx;
            c.OMSetRenderTargets(Some(&[Some(target.clone())]), None);
            c.OMSetBlendState(&self.blend, None, u32::MAX);
            c.RSSetState(&self.raster);
            c.RSSetViewports(Some(&[view]));
            c.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.IASetInputLayout(&self.layout);
            c.IASetVertexBuffers(0, 1, Some(&Some(vb)), Some(&(size_of::<Vertex>() as u32)), Some(&0));
            c.IASetIndexBuffer(&ib, DXGI_FORMAT_R32_UINT, 0);
            c.VSSetShader(&self.vs, None);
            c.VSSetConstantBuffers(0, Some(&[Some(self.screen.clone())]));
            c.PSSetShader(&self.ps, None);
            c.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
        }
        let (mut first_vertex, mut first_index) = (0, 0);
        for (clip, m) in &meshes {
            let px = |v: f32, max: u32| (v * points).round().clamp(0.0, max as f32) as i32;
            let r = RECT {
                left: px(clip.min.x, size[0]),
                top: px(clip.min.y, size[1]),
                right: px(clip.max.x, size[0]),
                bottom: px(clip.max.y, size[1]),
            };
            if let (Some((_, view)), true) = (self.textures.get(&m.texture_id), r.right > r.left && r.bottom > r.top) {
                // SAFETY: the ranges were written into the bound buffers above.
                unsafe {
                    self.ctx.RSSetScissorRects(Some(&[r]));
                    self.ctx.PSSetShaderResources(0, Some(&[Some(view.clone())]));
                    self.ctx.DrawIndexed(m.indices.len() as u32, first_index, first_vertex);
                }
            }
            first_vertex += m.vertices.len() as i32;
            first_index += m.indices.len() as u32;
        }
        Ok(())
    }

    fn upload(&mut self, id: TextureId, p: &Picture) -> Result<()> {
        let [w, h] = p.size;
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w as u32,
            Height: h as u32,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let data = D3D11_SUBRESOURCE_DATA {
            pSysMem: p.pixels.as_ptr().cast(),
            SysMemPitch: (w * size_of::<Color32>()) as u32,
            ..Default::default()
        };
        let (mut tex, mut view) = (None, None);
        // SAFETY: `pixels` holds w × h pixels (checked in `Pictures::update`).
        unsafe {
            self.device.CreateTexture2D(&desc, Some(&data), Some(&mut tex))?;
            let tex = made(tex);
            self.device.CreateShaderResourceView(&tex, None, Some(&mut view))?;
            self.textures.insert(id, (tex, made(view)));
        }
        Ok(())
    }
}

impl Pictures {
    /// Takes in egui's texture changes, and passes them to `gpu` if there is one right now.
    pub fn update(&mut self, delta: &mut TexturesDelta, gpu: Option<&mut Renderer>) -> Result<()> {
        let mut gpu = gpu;
        let mut result = Ok(());
        for (id, changes) in std::mem::take(&mut delta.set) {
            for change in changes {
                let ImageData::Color(image) = &change.image;
                let [w, h] = image.size;
                if w == 0 || h == 0 || image.pixels.len() != w * h {
                    continue;
                }
                let Some([x, y]) = change.pos else {
                    self.0.insert(id, Picture { size: image.size, pixels: image.pixels.clone() });
                    // Made when it's first drawn (`draw`).
                    if let Some(g) = &mut gpu {
                        g.textures.remove(&id);
                    }
                    continue;
                };
                let Some(p) = self.0.get_mut(&id).filter(|p| x + w <= p.size[0] && y + h <= p.size[1]) else {
                    continue;
                };
                for (row, from) in image.pixels.chunks_exact(w).enumerate() {
                    let at = (y + row) * p.size[0] + x;
                    p.pixels[at..at + w].copy_from_slice(from);
                }
                if let Some((g, (tex, _))) = gpu.as_ref().and_then(|g| Some((g, g.textures.get(&id)?))) {
                    let area = D3D11_BOX {
                        left: x as u32,
                        top: y as u32,
                        front: 0,
                        right: (x + w) as u32,
                        bottom: (y + h) as u32,
                        back: 1,
                    };
                    let pitch = (w * size_of::<Color32>()) as u32;
                    // SAFETY: the area is inside the texture, and `pixels` covers it.
                    unsafe { g.ctx.UpdateSubresource(tex, 0, Some(&area), image.pixels.as_ptr().cast(), pitch, 0) };
                }
            }
        }
        for id in std::mem::take(&mut delta.free) {
            self.0.remove(&id);
            if let Some(g) = &mut gpu {
                g.textures.remove(&id);
            }
        }
        if let Some(g) = gpu {
            // SAFETY: asks the device for its state only.
            result = unsafe { g.device.GetDeviceRemovedReason() };
        }
        result
    }
}
