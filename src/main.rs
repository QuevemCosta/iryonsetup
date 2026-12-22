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

    let native_options = eframe::NativeOptions {
        viewport,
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
