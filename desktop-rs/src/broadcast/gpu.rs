//! The Direct3D 11 device a live runs on: capture, colour conversion and the hardware
//! encoder all share it, so a frame never leaves the GPU between them.

use anyhow::{Context, Result};
use windows::Win32::Foundation::{HMODULE, LUID};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0,
    D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread,
};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory4};
use windows::core::Interface;

pub struct Gpu {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    /// The adapter asked for, when one was (the GPU encoder's).
    pub adapter: Option<LUID>,
}

// SAFETY: the device is created multithread-protected (below), which is what lets the
// capture thread, the encoder and Media Foundation's own threads share it.
unsafe impl Send for Gpu {}
unsafe impl Sync for Gpu {}

impl Gpu {
    /// On the adapter with this LUID (the hardware encoder's), or the default one.
    pub fn new(luid: Option<LUID>) -> Result<Self> {
        let adapter = luid.and_then(|luid| adapter_by_luid(luid).ok());
        let driver = if adapter.is_some() {
            D3D_DRIVER_TYPE_UNKNOWN
        } else {
            D3D_DRIVER_TYPE_HARDWARE
        };
        let mut device = None;
        let mut context = None;
        // SAFETY: plain out-parameters, all owned here.
        unsafe {
            D3D11CreateDevice(
                adapter.as_ref(),
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .context("Direct3D 11")?;
        }
        let device: ID3D11Device = device.context("no Direct3D device")?;
        let context: ID3D11DeviceContext = context.context("no Direct3D context")?;
        let multithread: ID3D11Multithread = context.cast()?;
        // SAFETY: a plain flag on a live context.
        unsafe {
            let _ = multithread.SetMultithreadProtected(true);
        }
        Ok(Self {
            device,
            context,
            adapter: luid.filter(|_| adapter.is_some()),
        })
    }
}

fn adapter_by_luid(luid: LUID) -> Result<IDXGIAdapter> {
    // SAFETY: factory calls with owned values.
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory1()?;
        Ok(factory.EnumAdapterByLuid(luid)?)
    }
}
