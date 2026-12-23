//! Ponto de entrada do **Iryon Setup**.
//!
//! Valida a versão do sistema operacional logo na inicialização e inicia a
//! interface de terminal interativa (TUI) sem dependência de drivers gráficos.

mod oem;
mod optimizations;
mod os;
mod programs;
mod startup;
mod system;
mod tui;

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

    // 2. Inicia a interface TUI (sem dependência de GPU/OpenGL/DirectX)
    if let Err(e) = tui::run(os_version) {
        show_fatal_error_dialog(
            "Iryon Setup - Erro no Terminal",
            &format!("Não foi possível iniciar a interface de terminal: {e}"),
        );
        std::process::exit(1);
    }
}
