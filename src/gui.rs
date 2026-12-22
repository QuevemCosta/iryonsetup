//! Interface gráfica nativa e leve do Iryon Setup utilizando `eframe` / `egui`.
//!
//! Mantém o consumo de memória RAM mínimo por não depender de WebView/Chromium.
//! A interface apenas exibe o estado e coleta as escolhas do usuário, delegando
//! toda a lógica de sistema para `crate::optimizations`.

use std::sync::mpsc::Receiver;
use std::time::Duration;

use eframe::egui;

use crate::oem::{convert_and_install_logo, pick_logo_image_file, OemInfo};
use crate::optimizations::{
    apply_pending_changes, load_optimizations_for_os, OptimizationItem, OptimizationScope,
};
use crate::os::WindowsVersion;
use crate::programs::{
    is_winget_available, load_essential_programs, start_batch_install, InstallProgressEvent,
    ProgramCategory, ProgramInstallState, ProgramItem,
};
use crate::system::powershell::run_powershell;

/// Abas principais da aplicação.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Optimizations,
    /// Edição de informações OEM no Registro (`OEMInformation`).
    OemInfo,
    /// Instalação de programas essenciais de terceiros via `winget`.
    Programs,
}

/// Estado visual da aplicação `egui`.
pub struct IryonApp {
    os_version: WindowsVersion,
    items: Vec<OptimizationItem>,
    oem_info: OemInfo,
    programs: Vec<ProgramItem>,
    install_rx: Option<Receiver<InstallProgressEvent>>,
    active_tab: ActiveTab,
    status_message: Option<String>,
    status_is_error: bool,
    needs_explorer_restart: bool,
}

impl IryonApp {
    /// Inicializa a aplicação já realizando a leitura bidirecional do Registro
    /// e pacotes instalados para preencher os checkboxes e campos OEM corretamente.
    pub fn new(os_version: WindowsVersion) -> Self {
        let items = load_optimizations_for_os(os_version);
        let oem_info = OemInfo::load_from_registry();
        let programs = load_essential_programs();
        Self {
            os_version,
            items,
            oem_info,
            programs,
            install_rx: None,
            active_tab: ActiveTab::Optimizations,
            status_message: None,
            status_is_error: false,
            needs_explorer_restart: false,
        }
    }

    /// Processa eventos vindos da thread de instalação do `winget`.
    fn poll_install_events(&mut self, ctx: &egui::Context) {
        let mut finished_batch = false;

        if let Some(rx) = &self.install_rx {
            while let Ok(event) = rx.try_recv() {
                match event {
                    InstallProgressEvent::Started {
                        winget_id,
                        name,
                        index,
                        total,
                    } => {
                        if let Some(p) = self
                            .programs
                            .iter_mut()
                            .find(|p| p.entry.winget_id == winget_id)
                        {
                            p.state = ProgramInstallState::Installing;
                        }
                        self.status_is_error = false;
                        self.status_message =
                            Some(format!("Instalando ({index}/{total}): {name}..."));
                    }
                    InstallProgressEvent::FinishedItem { winget_id, result } => {
                        if let Some(p) = self
                            .programs
                            .iter_mut()
                            .find(|p| p.entry.winget_id == winget_id)
                        {
                            p.state = match result {
                                Ok(()) => {
                                    p.selected = false;
                                    ProgramInstallState::Installed
                                }
                                Err(err) => ProgramInstallState::Failed(err),
                            };
                        }
                    }
                    InstallProgressEvent::CompletedAll {
                        success_count,
                        error_count,
                    } => {
                        finished_batch = true;
                        if error_count == 0 {
                            self.status_is_error = false;
                            self.status_message = Some(format!(
                                "{success_count} programa(s) instalado(s)/atualizado(s) com sucesso."
                            ));
                        } else {
                            self.status_is_error = true;
                            self.status_message = Some(format!(
                                "Instalação concluída: {success_count} sucesso(s), {error_count} falha(s)."
                            ));
                        }
                    }
                }
            }
        }

        if finished_batch {
            self.install_rx = None;
        } else if self.install_rx.is_some() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    /// Renderiza uma categoria da aba de Programas Essenciais.
    fn render_program_category(
        &mut self,
        ui: &mut egui::Ui,
        heading: &str,
        category: ProgramCategory,
    ) {
        let is_installing = self.install_rx.is_some();

        ui.add_space(6.0);
        ui.label(egui::RichText::new(heading).strong().size(15.0));
        ui.separator();

        for item in self
            .programs
            .iter_mut()
            .filter(|p| p.entry.category == category)
        {
            ui.horizontal(|ui| {
                ui.add_enabled(
                    !is_installing,
                    egui::Checkbox::new(&mut item.selected, item.entry.name),
                );

                ui.label(
                    egui::RichText::new(format!("({})", item.entry.winget_id))
                        .small()
                        .color(egui::Color32::GRAY),
                );

                match &item.state {
                    ProgramInstallState::Idle => {}
                    ProgramInstallState::Installing => {
                        ui.spinner();
                        ui.label(
                            egui::RichText::new("Instalando...")
                                .small()
                                .color(egui::Color32::from_rgb(100, 180, 255)),
                        );
                    }
                    ProgramInstallState::Installed => {
                        ui.label(
                            egui::RichText::new("Instalado")
                                .small()
                                .color(egui::Color32::from_rgb(110, 210, 130)),
                        );
                    }
                    ProgramInstallState::Failed(err) => {
                        ui.label(
                            egui::RichText::new(format!("Erro: {err}"))
                                .small()
                                .color(egui::Color32::from_rgb(240, 100, 100)),
                        );
                    }
                }
            });

            ui.indent(item.entry.winget_id, |ui| {
                ui.label(
                    egui::RichText::new(item.entry.description)
                        .small()
                        .color(egui::Color32::GRAY),
                );
            });
            ui.add_space(4.0);
        }
    }

    /// Conta quantos checkboxes possuem alterações pendentes em relação ao estado inicial.
    fn pending_changes_count(&self) -> usize {
        self.items
            .iter()
            .filter(|item| item.checked != item.initial_state)
            .count()
    }

    /// Renderiza um grupo de otimizações pertencente a um escopo específico.
    fn render_scope_section(&mut self, ui: &mut egui::Ui, heading: &str, scope: OptimizationScope) {
        let has_items = self.items.iter().any(|i| i.scope == scope);
        if !has_items {
            return;
        }

        ui.add_space(6.0);
        ui.heading(heading);
        ui.separator();

        for item in self.items.iter_mut().filter(|i| i.scope == scope) {
            ui.horizontal(|ui| {
                let changed = item.checked != item.initial_state;
                let label = if changed {
                    format!("{} *", item.title)
                } else {
                    item.title.to_string()
                };

                ui.checkbox(&mut item.checked, label);
            });
            ui.indent(item.title, |ui| {
                ui.label(
                    egui::RichText::new(item.description)
                        .small()
                        .color(egui::Color32::GRAY),
                );
            });
            ui.add_space(4.0);
        }
    }
}

impl eframe::App for IryonApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_install_events(ctx);

        egui::TopBottomPanel::top("header_panel").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.heading("Iryon Setup");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(format!("SO: {}", self.os_version.display_name()))
                            .strong()
                            .color(egui::Color32::from_rgb(100, 180, 255)),
                    );
                });
            });

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut self.active_tab,
                    ActiveTab::Optimizations,
                    "Otimizações do Sistema",
                );
                ui.selectable_value(
                    &mut self.active_tab,
                    ActiveTab::OemInfo,
                    "Informações OEM",
                );
                ui.selectable_value(
                    &mut self.active_tab,
                    ActiveTab::Programs,
                    "Programas Essenciais",
                );
            });
            ui.add_space(4.0);
        });

        egui::TopBottomPanel::bottom("footer_panel").show(ctx, |ui| {
            ui.add_space(6.0);

            if let Some(msg) = &self.status_message {
                let color = if self.status_is_error {
                    egui::Color32::from_rgb(240, 100, 100)
                } else {
                    egui::Color32::from_rgb(110, 210, 130)
                };
                ui.label(egui::RichText::new(msg).color(color));
                ui.add_space(4.0);
            }

            match self.active_tab {
                ActiveTab::Optimizations => {
                    ui.horizontal(|ui| {
                        let pending = self.pending_changes_count();
                        let btn_text = if pending > 0 {
                            format!("Salvar / Aplicar Alterações ({pending})")
                        } else {
                            "Salvar / Aplicar Alterações".to_string()
                        };

                        if ui.button(btn_text).clicked() {
                            let summary = apply_pending_changes(&mut self.items);
                            if summary.errors.is_empty() {
                                self.status_is_error = false;
                                if summary.applied_count == 0 {
                                    self.status_message =
                                        Some("Nenhuma alteração pendente para aplicar.".to_string());
                                } else {
                                    self.needs_explorer_restart |= summary.needs_explorer_restart;
                                    let restart_hint = if self.needs_explorer_restart {
                                        " Recomenda-se reiniciar o Explorer ou o sistema."
                                    } else {
                                        ""
                                    };
                                    self.status_message = Some(format!(
                                        "{} alteração(ões) aplicada(s) com sucesso.{restart_hint}",
                                        summary.applied_count
                                    ));
                                }
                            } else {
                                self.status_is_error = true;
                                self.status_message = Some(format!(
                                    "Aplicado(s): {}. Erros: {}",
                                    summary.applied_count,
                                    summary.errors.join(" | ")
                                ));
                            }
                        }

                        if self.needs_explorer_restart && ui.button("Reiniciar Explorer").clicked() {
                            let _ = run_powershell(
                                "Stop-Process -Name explorer -Force; Start-Process explorer.exe",
                            );
                            self.needs_explorer_restart = false;
                            self.status_is_error = false;
                            self.status_message =
                                Some("Windows Explorer reiniciado com sucesso.".to_string());
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Recarregar Estado").clicked() {
                                self.items = load_optimizations_for_os(self.os_version);
                                self.status_is_error = false;
                                self.status_message =
                                    Some("Estado do Registro e pacotes recarregado.".to_string());
                            }
                        });
                    });
                }
                ActiveTab::OemInfo => {
                    ui.horizontal(|ui| {
                        if ui.button("Salvar Informações OEM").clicked() {
                            // Se o usuário colou manualmente um caminho PNG/JPG, converte antes de salvar
                            let trimmed_logo = self.oem_info.logo.trim().to_string();
                            let lower = trimmed_logo.to_lowercase();
                            let mut logo_err: Option<String> = None;
                            if lower.ends_with(".png")
                                || lower.ends_with(".jpg")
                                || lower.ends_with(".jpeg")
                            {
                                match convert_and_install_logo(std::path::Path::new(&trimmed_logo)) {
                                    Ok(dest_path) => self.oem_info.logo = dest_path,
                                    Err(err) => logo_err = Some(err),
                                }
                            }

                            if let Some(err) = logo_err {
                                self.status_is_error = true;
                                self.status_message = Some(err);
                            } else {
                                match self.oem_info.save_to_registry() {
                                    Ok(()) => {
                                        self.status_is_error = false;
                                        self.status_message = Some(
                                            "Informações OEM gravadas no Registro com sucesso."
                                                .to_string(),
                                        );
                                    }
                                    Err(err) => {
                                        self.status_is_error = true;
                                        self.status_message = Some(err);
                                    }
                                }
                            }
                        }

                        if ui.button("Preencher Padrão Iryon").clicked() {
                            self.oem_info = OemInfo::default();
                            self.status_is_error = false;
                            self.status_message = Some(
                                "Campos preenchidos com o padrão Iryon. Clique em Salvar para aplicar."
                                    .to_string(),
                            );
                        }

                        if ui.button("Limpar / Remover").clicked() {
                            match self.oem_info.clear_from_registry() {
                                Ok(()) => {
                                    self.status_is_error = false;
                                    self.status_message = Some(
                                        "Chaves OEM removidas do Registro.".to_string(),
                                    );
                                }
                                Err(err) => {
                                    self.status_is_error = true;
                                    self.status_message = Some(err);
                                }
                            }
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Recarregar").clicked() {
                                self.oem_info = OemInfo::load_from_registry();
                                self.status_is_error = false;
                                self.status_message =
                                    Some("Informações OEM recarregadas do Registro.".to_string());
                            }
                        });
                    });
                }
                ActiveTab::Programs => {
                    let is_installing = self.install_rx.is_some();
                    let selected_count = self.programs.iter().filter(|p| p.selected).count();

                    ui.horizontal(|ui| {
                        let btn_text = if is_installing {
                            "Instalando...".to_string()
                        } else if selected_count > 0 {
                            format!("Instalar Selecionados ({selected_count})")
                        } else {
                            "Instalar Selecionados".to_string()
                        };

                        if ui
                            .add_enabled(
                                !is_installing && selected_count > 0,
                                egui::Button::new(btn_text),
                            )
                            .clicked()
                        {
                            if !is_winget_available() {
                                self.status_is_error = true;
                                self.status_message = Some(
                                    "winget.exe não encontrado. Instale o 'Instalador de Aplicativo' na Microsoft Store."
                                        .to_string(),
                                );
                            } else {
                                let entries: Vec<_> = self
                                    .programs
                                    .iter()
                                    .filter(|p| p.selected)
                                    .map(|p| p.entry)
                                    .collect();
                                self.install_rx = Some(start_batch_install(entries));
                            }
                        }

                        if ui
                            .add_enabled(!is_installing, egui::Button::new("Selecionar Todos"))
                            .clicked()
                        {
                            for p in &mut self.programs {
                                p.selected = true;
                            }
                        }

                        if ui
                            .add_enabled(!is_installing, egui::Button::new("Limpar Seleção"))
                            .clicked()
                        {
                            for p in &mut self.programs {
                                p.selected = false;
                            }
                        }
                    });
                }
            }
            ui.add_space(6.0);
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| match self.active_tab {
                ActiveTab::Optimizations => {
                    self.render_scope_section(
                        ui,
                        "Otimizações Comuns (Windows 10 e 11)",
                        OptimizationScope::Common,
                    );

                    if self.os_version.is_win10() {
                        self.render_scope_section(
                            ui,
                            "Exclusivos do Windows 10",
                            OptimizationScope::Windows10,
                        );
                    }

                    if self.os_version.is_win11() {
                        self.render_scope_section(
                            ui,
                            "Exclusivos do Windows 11",
                            OptimizationScope::Windows11,
                        );
                    }
                }
                ActiveTab::OemInfo => {
                    ui.add_space(6.0);
                    ui.heading("Informações do Sistema (OEMInformation)");
                    ui.label(
                        egui::RichText::new(
                            r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\OEMInformation",
                        )
                        .small()
                        .color(egui::Color32::GRAY),
                    );
                    ui.separator();
                    ui.add_space(6.0);

                    let defaults = OemInfo::default();
                    egui::Grid::new("oem_grid")
                        .num_columns(2)
                        .spacing([12.0, 10.0])
                        .show(ui, |ui| {
                            ui.label("Fabricante (Manufacturer):");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.oem_info.manufacturer)
                                    .desired_width(380.0)
                                    .hint_text(&defaults.manufacturer),
                            );
                            ui.end_row();

                            ui.label("Modelo (Model):");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.oem_info.model)
                                    .desired_width(380.0)
                                    .hint_text(&defaults.model),
                            );
                            ui.end_row();

                            ui.label("Telefone (SupportPhone):");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.oem_info.support_phone)
                                    .desired_width(380.0)
                                    .hint_text(&defaults.support_phone),
                            );
                            ui.end_row();

                            ui.label("Horário (SupportHours):");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.oem_info.support_hours)
                                    .desired_width(380.0)
                                    .hint_text(&defaults.support_hours),
                            );
                            ui.end_row();

                            ui.label("Site (SupportURL):");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.oem_info.support_url)
                                    .desired_width(380.0)
                                    .hint_text(&defaults.support_url),
                            );
                            ui.end_row();

                            ui.label("Logo (.bmp) (Logo):");
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.oem_info.logo)
                                        .desired_width(245.0)
                                        .hint_text(&defaults.logo),
                                );
                                if ui.button("Selecionar PNG/JPG...").clicked() {
                                    if let Some(path) = pick_logo_image_file() {
                                        match convert_and_install_logo(&path) {
                                            Ok(dest_path) => {
                                                self.oem_info.logo = dest_path;
                                                self.status_is_error = false;
                                                self.status_message = Some(
                                                    "Logo convertido para BMP 120×120 em C:\\Windows\\System32\\oemlogo.bmp. Clique em Salvar para gravar no Registro."
                                                        .to_string(),
                                                );
                                            }
                                            Err(err) => {
                                                self.status_is_error = true;
                                                self.status_message = Some(err);
                                            }
                                        }
                                    }
                                }
                            });
                            ui.end_row();
                        });

                    ui.add_space(10.0);
                    ui.label(
                        egui::RichText::new(
                            "Dica: selecione um PNG/JPG para conversão automática para BMP 120×120. Campos em branco são removidos do Registro.",
                        )
                        .small()
                        .color(egui::Color32::GRAY),
                    );
                }
                ActiveTab::Programs => {
                    ui.add_space(6.0);
                    ui.heading("Instalação de Programas Essenciais (winget)");
                    ui.label(
                        egui::RichText::new(
                            "Selecione os aplicativos desejados para instalação silenciosa via winget.",
                        )
                        .small()
                        .color(egui::Color32::GRAY),
                    );

                    self.render_program_category(ui, "Navegadores", ProgramCategory::Browsers);
                    self.render_program_category(
                        ui,
                        "Utilitários e Produtividade",
                        ProgramCategory::UtilitiesAndProductivity,
                    );
                }
            });
        });
    }
}
