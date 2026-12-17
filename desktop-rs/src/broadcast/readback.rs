//! NV12 pictures from the GPU into memory, for Windows' software encoder: a staging copy,
//! mapped and packed into one buffer (luma rows, then the interleaved chroma rows).

use anyhow::{Context, Result};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_STAGING, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_NV12, DXGI_SAMPLE_DESC};

use super::convert::Nv12Texture;
use super::gpu::Gpu;

#[derive(Default)]
pub struct Readback {
    staging: Option<(ID3D11Texture2D, u32, u32)>,
}

impl Readback {
    pub fn read(&mut self, gpu: &Gpu, picture: &Nv12Texture) -> Result<Vec<u8>> {
        let (width, height) = (picture.width, picture.height);
        let staging = self.staging_for(gpu, width, height)?;
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: the mapping is read only within the rows and pitch it reports (an NV12
        // mapping holds `height` luma rows then `height / 2` chroma rows, both at that
        // pitch), and unmapped before returning.
        unsafe {
            gpu.context.CopyResource(&staging, &picture.texture);
            gpu.context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .context("leitura da imagem")?;
            let pitch = mapped.RowPitch as usize;
            let rows = height as usize * 3 / 2;
            let source = std::slice::from_raw_parts(mapped.pData as *const u8, pitch * rows);
            let row_bytes = width as usize;
            let mut packed = Vec::with_capacity(row_bytes * rows);
            for row in source.chunks_exact(pitch).take(rows) {
                packed.extend_from_slice(&row[..row_bytes]);
            }
            gpu.context.Unmap(&staging, 0);
            Ok(packed)
        }
    }

    fn staging_for(&mut self, gpu: &Gpu, width: u32, height: u32) -> Result<ID3D11Texture2D> {
        if let Some((texture, w, h)) = &self.staging
            && (*w, *h) == (width, height)
        {
            return Ok(texture.clone());
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_NV12,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..Default::default()
        };
        let mut texture = None;
        // SAFETY: out-parameter owned here.
        unsafe {
            gpu.device
                .CreateTexture2D(&desc, None, Some(&mut texture))?
        };
        let texture: ID3D11Texture2D = texture.context("staging texture")?;
        self.staging = Some((texture.clone(), width, height));
        Ok(texture)
    }
}
