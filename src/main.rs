//! Ponto de entrada do **Iryon Setup**.
//!
//! Oculta a janela de console no Windows (`windows_subsystem = "windows"`),
//! valida a versão do sistema operacional logo na inicialização e inicia a
//! interface gráfica nativa (`eframe`/`egui`).

#![cfg_attr(windows, windows_subsystem = "windows")]

mod gui;
mod oem;
mod optimizations;
mod os;
mod program_icons;
mod programs;
mod startup;
mod system;

use gui::IryonApp;
use os::{detect_supported_os, show_fatal_error_dialog};

fn main() {
    // 1. Guarda de plataforma: bloqueia qualquer SO que não seja Windows 10 ou 11
    let os_version = match detect_supported_os() {
        Ok(ver) => ver,
        Err(err_msg) => {
            show_fatal_error_dialog("Iryon Setup - Sistema Incompatível", &err_msg);
            std::process::exit(1);
        }
    };

    // 2. Configura janela nativa leve, centralizada e com ícone da aplicação
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_inner_size([860.0, 620.0])
        .with_min_inner_size([720.0, 520.0])
        .with_title("Iryon Setup - Otimizador Windows 10/11");

    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")) {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }

    let wgpu_options = eframe::egui_wgpu::WgpuConfiguration {
        wgpu_setup: eframe::egui_wgpu::WgpuSetup::CreateNew(
            eframe::egui_wgpu::WgpuSetupCreateNew {
                native_adapter_selector: Some(std::sync::Arc::new(select_best_wgpu_adapter)),
                ..Default::default()
            },
        ),
        ..Default::default()
    };

    let native_options = eframe::NativeOptions {
        viewport,
        wgpu_options,
        ..Default::default()
    };

    // 3. Inicia o loop da interface gráfica
    if let Err(e) = eframe::run_native(
        "Iryon Setup",
        native_options,
        Box::new(move |_cc| Ok(Box::new(IryonApp::new(os_version)))),
    ) {
        show_fatal_error_dialog(
            "Iryon Setup - Erro Gráfico",
            &format!("Não foi possível iniciar a interface gráfica: {e}"),
        );
        std::process::exit(1);
    }
}

/// Seleciona o melhor adaptador `wgpu` compatível com a superfície, priorizando
/// GPUs dedicadas/integradas e aceitando adaptadores de software (ex.: WARP DX12)
/// como fallback para VMs e ambientes sem aceleração 3D.
fn select_best_wgpu_adapter(
    adapters: &[eframe::egui_wgpu::wgpu::Adapter],
    surface: Option<&eframe::egui_wgpu::wgpu::Surface<'_>>,
) -> Result<eframe::egui_wgpu::wgpu::Adapter, String> {
    use eframe::egui_wgpu::wgpu::{Backend, DeviceType};

    let priority = |adapter: &eframe::egui_wgpu::wgpu::Adapter| -> (u8, u8) {
        let info = adapter.get_info();
        let dev_rank = match info.device_type {
            DeviceType::DiscreteGpu => 0,
            DeviceType::IntegratedGpu => 1,
            DeviceType::VirtualGpu => 2,
            DeviceType::Other => 3,
            DeviceType::Cpu => 4,
        };
        let backend_rank = match info.backend {
            Backend::Dx12 => 0,
            Backend::Vulkan => 1,
            Backend::Gl => 2,
            _ => 3,
        };
        (dev_rank, backend_rank)
    };

    adapters
        .iter()
        .filter(|adapter| surface.map_or(true, |s| adapter.is_surface_supported(s)))
        .min_by_key(|adapter| priority(adapter))
        .cloned()
        .ok_or_else(|| {
            format!(
                "Nenhum adaptador gráfico compatível encontrado ({} verificado(s))",
                adapters.len()
            )
        })
}
