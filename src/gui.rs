//! Interface gráfica nativa e leve do Iryon Setup utilizando `eframe` / `egui`.
//!
//! Implementa temas Claro/Escuro persistentes, layout responsivo sem vazamento
//! horizontal, ícones dos programas essenciais e pré-visualização OEM 120×120.

use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use eframe::egui::{self, Color32, Label, Margin, RichText, CornerRadius, Stroke, Vec2};

use crate::oem::{convert_and_install_logo, format_br_phone, pick_logo_image_file, OemInfo};
use crate::optimizations::{
    apply_pending_changes, load_optimizations_for_os, OptimizationId, OptimizationItem,
    OptimizationScope,
};
use crate::os::WindowsVersion;
use crate::program_icons::load_program_icon;
use crate::programs::{
    is_winget_available, load_essential_programs, start_batch_install, start_winget_install,
    InstallProgressEvent, ProgramCategory, ProgramInstallState, ProgramItem,
};
use crate::startup::{apply_startup_changes, load_startup_items, StartupItem};
use crate::system::powershell::run_powershell;
use crate::system::registry::{read_string, write_string, RegRoot};

const THEME_REG_SUBKEY: &str = r"Software\IryonSetup";
const THEME_REG_VALUE: &str = "Theme";

/// Tema visual da aplicação.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThemeMode {
    Dark,
    Light,
}

impl ThemeMode {
    fn load() -> Self {
        match read_string(RegRoot::Hkcu, THEME_REG_SUBKEY, THEME_REG_VALUE).as_deref() {
            Some("light") => Self::Light,
            _ => Self::Dark,
        }
    }

    fn save(self) {
        let val = match self {
            Self::Dark => "dark",
            Self::Light => "light",
        };
        let _ = write_string(RegRoot::Hkcu, THEME_REG_SUBKEY, THEME_REG_VALUE, val);
    }

    fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    fn palette(self) -> ThemePalette {
        match self {
            Self::Dark => ThemePalette {
                bg_main: Color32::from_rgb(0x1F, 0x24, 0x2B),
                bg_card: Color32::from_rgb(0x2A, 0x30, 0x3A),
                bg_input: Color32::from_rgb(0x18, 0x1C, 0x22),
                border: Color32::from_rgb(0x36, 0x3E, 0x4A),
                text_primary: Color32::from_rgb(0xF1, 0xF5, 0xF9),
                text_secondary: Color32::from_rgb(0x94, 0xA3, 0xB8),
                accent: Color32::from_rgb(0x0E, 0x74, 0x90),
                accent_hover: Color32::from_rgb(0x15, 0x5E, 0x75),
                selected_tint: Color32::from_rgb(0x1E, 0x36, 0x42),
                secondary_btn_bg: Color32::from_rgb(0x32, 0x39, 0x44),
                os_badge_bg: Color32::from_rgb(0x22, 0x30, 0x3E),
                os_badge_text: Color32::from_rgb(0x7D, 0xD3, 0xFC),
                status_ok: Color32::from_rgb(0x4A, 0xDE, 0x80),
                status_err: Color32::from_rgb(0xF8, 0x71, 0x71),
                is_dark: true,
            },
            Self::Light => ThemePalette {
                bg_main: Color32::from_rgb(0xF3, 0xF4, 0xF6),
                bg_card: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                bg_input: Color32::from_rgb(0xF9, 0xFA, 0xFB),
                border: Color32::from_rgb(0xD1, 0xD5, 0xDB),
                text_primary: Color32::from_rgb(0x11, 0x18, 0x27),
                text_secondary: Color32::from_rgb(0x4B, 0x55, 0x63),
                accent: Color32::from_rgb(0x0E, 0x74, 0x90),
                accent_hover: Color32::from_rgb(0x08, 0x91, 0xB2),
                selected_tint: Color32::from_rgb(0xE6, 0xF4, 0xF7),
                secondary_btn_bg: Color32::from_rgb(0xE5, 0xE7, 0xEB),
                os_badge_bg: Color32::from_rgb(0xE0, 0xF2, 0xFE),
                os_badge_text: Color32::from_rgb(0x03, 0x69, 0xA1),
                status_ok: Color32::from_rgb(0x15, 0x80, 0x3D),
                status_err: Color32::from_rgb(0xB9, 0x1C, 0x1C),
                is_dark: false,
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct ThemePalette {
    bg_main: Color32,
    bg_card: Color32,
    bg_input: Color32,
    border: Color32,
    text_primary: Color32,
    text_secondary: Color32,
    accent: Color32,
    accent_hover: Color32,
    selected_tint: Color32,
    secondary_btn_bg: Color32,
    os_badge_bg: Color32,
    os_badge_text: Color32,
    status_ok: Color32,
    status_err: Color32,
    is_dark: bool,
}

/// Abas principais da aplicação.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Optimizations,
    Startup,
    OemInfo,
    Programs,
}

/// Modal centralizado para feedback claro de sucesso ou erro com possível solução.
#[derive(Debug, Clone)]
struct FeedbackModal {
    is_error: bool,
    title: String,
    message: String,
    solution: Option<String>,
    offer_restart_explorer: bool,
    offer_install_winget: bool,
}

/// Estado visual da aplicação `egui`.
pub struct IryonApp {
    os_version: WindowsVersion,
    items: Vec<OptimizationItem>,
    startup_items: Vec<StartupItem>,
    oem_info: OemInfo,
    programs: Vec<ProgramItem>,
    install_rx: Option<Receiver<InstallProgressEvent>>,
    winget_available: bool,
    winget_install_rx: Option<Receiver<Result<(), String>>>,
    feedback_modal: Option<FeedbackModal>,
    active_tab: ActiveTab,
    theme_mode: ThemeMode,
    applied_theme: Option<ThemeMode>,
    status_message: Option<String>,
    status_is_error: bool,
    needs_explorer_restart: bool,
    app_logo_tex: Option<egui::TextureHandle>,
    program_icons: HashMap<&'static str, egui::TextureHandle>,
    oem_preview_tex: Option<egui::TextureHandle>,
    oem_preview_loaded_path: String,
}

impl IryonApp {
    /// Inicializa a aplicação já realizando a leitura bidirecional do Registro
    /// e pacotes instalados para preencher os checkboxes e campos OEM corretamente.
    pub fn new(os_version: WindowsVersion) -> Self {
        let items = load_optimizations_for_os(os_version);
        let startup_items = load_startup_items();
        let oem_info = OemInfo::load_from_registry();
        let programs = load_essential_programs();
        let theme_mode = ThemeMode::load();
        let winget_available = is_winget_available();
        Self {
            os_version,
            items,
            startup_items,
            oem_info,
            programs,
            install_rx: None,
            winget_available,
            winget_install_rx: None,
            feedback_modal: None,
            active_tab: ActiveTab::Optimizations,
            theme_mode,
            applied_theme: None,
            status_message: None,
            status_is_error: false,
            needs_explorer_restart: false,
            app_logo_tex: None,
            program_icons: HashMap::new(),
            oem_preview_tex: None,
            oem_preview_loaded_path: String::new(),
        }
    }

    fn show_success_modal(
        &mut self,
        title: impl Into<String>,
        message: impl Into<String>,
        solution: Option<String>,
        offer_restart_explorer: bool,
    ) {
        let msg = message.into();
        self.status_is_error = false;
        self.status_message = Some(msg.clone());
        self.feedback_modal = Some(FeedbackModal {
            is_error: false,
            title: title.into(),
            message: msg,
            solution,
            offer_restart_explorer,
            offer_install_winget: false,
        });
    }

    fn show_error_modal(
        &mut self,
        title: impl Into<String>,
        message: impl Into<String>,
        solution: Option<String>,
        offer_install_winget: bool,
    ) {
        let msg = message.into();
        self.status_is_error = true;
        self.status_message = Some(msg.clone());
        self.feedback_modal = Some(FeedbackModal {
            is_error: true,
            title: title.into(),
            message: msg,
            solution,
            offer_restart_explorer: false,
            offer_install_winget,
        });
    }

    fn suggest_solution(err: &str) -> String {
        let lower = err.to_lowercase();
        if lower.contains("acesso negado") || lower.contains("access is denied") || lower.contains("os error 5") {
            "Verifique se o antivírus ou política do Windows não está bloqueando a gravação no Registro ou pasta do sistema.".to_string()
        } else if lower.contains("0x80073cf3") || lower.contains("dependenc") || lower.contains("ui.xaml") || lower.contains("vclibs") {
            "Falta uma dependência do App Installer (VCLibs / UI.Xaml). Tente novamente com internet ativa ou atualize o \"Instalador de Aplicativo\" pela Microsoft Store.".to_string()
        } else if lower.contains("winget") || lower.contains("appinstaller") || lower.contains("desktopappinstaller") {
            "Tente instalar novamente com conexão à internet ativa ou abra a Microsoft Store e instale/atualize o \"Instalador de Aplicativo\".".to_string()
        } else if lower.contains("network") || lower.contains("rede") || lower.contains("resolve") || lower.contains("http") || lower.contains("connection") {
            "Verifique sua conexão com a internet, proxy ou firewall e tente novamente.".to_string()
        } else if lower.contains("imagem") || lower.contains("bmp") || lower.contains("png") || lower.contains("jpg") {
            "Verifique se o arquivo de imagem existe, não está corrompido e está no formato PNG, JPG ou BMP.".to_string()
        } else {
            "Tente recarregar o estado e repetir a operação. Se o problema persistir, verifique os detalhes da mensagem acima.".to_string()
        }
    }

    fn sync_theme_and_textures(&mut self, ctx: &egui::Context) {
        if self.applied_theme != Some(self.theme_mode) {
            self.applied_theme = Some(self.theme_mode);
            let p = self.theme_mode.palette();

            let mut visuals = if p.is_dark {
                egui::Visuals::dark()
            } else {
                egui::Visuals::light()
            };

            visuals.window_fill = p.bg_main;
            visuals.panel_fill = p.bg_main;
            visuals.extreme_bg_color = p.bg_input;
            visuals.faint_bg_color = p.bg_card;

            visuals.widgets.noninteractive.bg_fill = p.bg_card;
            visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
            visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);

            visuals.widgets.inactive.bg_fill = p.bg_input;
            visuals.widgets.inactive.weak_bg_fill = p.secondary_btn_bg;
            visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
            visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);

            visuals.widgets.hovered.bg_fill = p.bg_input;
            visuals.widgets.hovered.weak_bg_fill = p.secondary_btn_bg;
            visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.accent_hover);
            visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text_primary);

            visuals.widgets.active.bg_fill = p.accent;
            visuals.widgets.active.weak_bg_fill = p.accent;
            visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
            visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);

            visuals.selection.bg_fill = p.accent;
            visuals.selection.stroke = Stroke::new(1.0_f32, p.accent);

            ctx.set_visuals(visuals);
        }

        if self.app_logo_tex.is_none() {
            if let Ok(img) = image::load_from_memory(include_bytes!("../assets/icon.png")) {
                let rgba = img.to_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                let color_img = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                self.app_logo_tex = Some(ctx.load_texture(
                    "iryon_app_logo",
                    color_img,
                    egui::TextureOptions::LINEAR,
                ));
            }
        }

        if self.program_icons.is_empty() {
            for prog in &self.programs {
                let id = prog.entry.winget_id;
                let tex = load_program_icon(ctx, id);
                self.program_icons.insert(id, tex);
            }
        }
    }

    fn sync_oem_preview_texture(&mut self, ctx: &egui::Context, force_reload: bool) {
        let trimmed = self.oem_info.logo.trim();
        if !force_reload && trimmed == self.oem_preview_loaded_path {
            return;
        }
        self.oem_preview_loaded_path = trimmed.to_string();

        if trimmed.is_empty() || !Path::new(trimmed).exists() {
            self.oem_preview_tex = None;
            return;
        }

        if let Ok(img) = image::open(trimmed) {
            let rgba = img.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            let color_img = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
            self.oem_preview_tex = Some(ctx.load_texture(
                "oem_logo_preview",
                color_img,
                egui::TextureOptions::LINEAR,
            ));
        } else {
            self.oem_preview_tex = None;
        }
    }

    fn primary_button(
        ui: &mut egui::Ui,
        p: ThemePalette,
        text: &str,
        enabled: bool,
    ) -> egui::Response {
        let fill = if enabled {
            p.accent
        } else {
            p.secondary_btn_bg
        };
        let text_color = if enabled {
            Color32::WHITE
        } else {
            p.text_secondary
        };
        let btn = egui::Button::new(RichText::new(text).color(text_color).strong())
            .fill(fill)
            .stroke(Stroke::new(
                1.0_f32,
                if enabled { p.accent } else { p.border },
            ))
            .corner_radius(CornerRadius::same(6))
            .min_size(Vec2::new(0.0, 30.0));
        ui.add_enabled(enabled, btn)
    }

    fn secondary_button(
        ui: &mut egui::Ui,
        p: ThemePalette,
        text: &str,
        enabled: bool,
    ) -> egui::Response {
        let btn = egui::Button::new(RichText::new(text).color(p.text_primary))
            .fill(p.secondary_btn_bg)
            .stroke(Stroke::new(1.0_f32, p.border))
            .corner_radius(CornerRadius::same(6))
            .min_size(Vec2::new(0.0, 30.0));
        ui.add_enabled(enabled, btn)
    }

    fn info_tooltip_badge(ui: &mut egui::Ui, p: ThemePalette, tooltip: &str) {
        let badge = egui::Button::new(RichText::new("i").small().strong().color(p.text_secondary))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::new(1.0_f32, p.border))
            .corner_radius(CornerRadius::same(10))
            .min_size(Vec2::splat(18.0));
        ui.add(badge).on_hover_text(tooltip);
    }

    fn friendly_description(id: OptimizationId) -> &'static str {
        match id {
            OptimizationId::DisableTelemetry => {
                "Impede o envio de dados de uso e diagnóstico à Microsoft."
            }
            OptimizationId::DisableTransparency => {
                "Desliga transparências de janelas para economizar memória e GPU."
            }
            OptimizationId::OptimizeVisualEffects => {
                "Mantém apenas fontes suaves e miniaturas, deixando o sistema mais ágil."
            }
            OptimizationId::Win10RemoveBloatware => {
                "Desinstala Xbox, Clima, Notícias, Dicas, 3D Viewer e apps similares."
            }
            OptimizationId::Win10DisableNewsAndInterests => {
                "Oculta e desativa o feed de notícias da barra de tarefas."
            }
            OptimizationId::Win10DisableCortana => {
                "Bloqueia a inicialização e execução da Cortana em segundo plano."
            }
            OptimizationId::Win11DisableWidgets => {
                "Oculta o painel de Widgets da barra de tarefas."
            }
            OptimizationId::Win11DisableCopilot => {
                "Desabilita o botão e a integração do Windows Copilot."
            }
            OptimizationId::Win11DisableTeamsChat => {
                "Oculta o ícone e remove o pacote Microsoft Teams."
            }
            OptimizationId::Win11RemoveHeavyApps => {
                "Remove Vincular ao Celular, Cortana, Clipchamp, Xbox e Clima."
            }
        }
    }

    fn pending_changes_count(&self) -> usize {
        self.items
            .iter()
            .filter(|item| item.checked != item.initial_state)
            .count()
    }

    fn selected_optimizations_count(&self) -> usize {
        self.items.iter().filter(|item| item.checked).count()
    }

    fn poll_install_events(&mut self, ctx: &egui::Context) {
        let mut completed: Option<(usize, usize)> = None;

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
                        completed = Some((success_count, error_count));
                    }
                }
            }
        }

        if let Some((success_count, error_count)) = completed {
            self.install_rx = None;
            if error_count == 0 {
                self.show_success_modal(
                    "Instalação concluída",
                    format!(
                        "{success_count} programa(s) instalado(s)/atualizado(s) com sucesso."
                    ),
                    None,
                    false,
                );
            } else {
                let msg = format!(
                    "Instalação concluída com falhas: {success_count} sucesso(s), {error_count} falha(s)."
                );
                self.show_error_modal(
                    "Falha ao instalar programas",
                    msg,
                    Some("Passe o mouse sobre \"Erro\" no card do aplicativo para ver o detalhe, verifique sua conexão com a internet e tente novamente.".to_string()),
                    false,
                );
            }
        } else if self.install_rx.is_some() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }

        // Acompanha instalação do próprio winget
        let mut winget_done = None;
        if let Some(rx) = &self.winget_install_rx {
            if let Ok(res) = rx.try_recv() {
                winget_done = Some(res);
            } else {
                ctx.request_repaint_after(Duration::from_millis(200));
            }
        }
        if let Some(res) = winget_done {
            self.winget_install_rx = None;
            match res {
                Ok(()) => {
                    self.winget_available = true;
                    self.show_success_modal(
                        "Winget instalado",
                        "O winget (Instalador de Aplicativo) foi instalado e está pronto para uso.",
                        None,
                        false,
                    );
                }
                Err(err) => {
                    self.winget_available = is_winget_available();
                    let sol = Self::suggest_solution(&err);
                    self.show_error_modal(
                        "Não foi possível instalar o Winget",
                        format!("Falha ao instalar o winget: {err}"),
                        Some(format!(
                            "{sol} Alternativamente, abra a Microsoft Store e atualize o \"Instalador de Aplicativo\"."
                        )),
                        true,
                    );
                }
            }
        }
    }

    fn render_header(&mut self, ui: &mut egui::Ui) {
        let p = self.theme_mode.palette();

        ui.horizontal(|ui| {
            if let Some(tex) = &self.app_logo_tex {
                ui.image(egui::load::SizedTexture::new(tex.id(), Vec2::splat(26.0)));
                ui.add_space(4.0);
            }
            ui.label(
                RichText::new("Iryon Setup")
                    .strong()
                    .size(18.0)
                    .color(p.text_primary),
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let theme_label = match self.theme_mode {
                    ThemeMode::Dark => "Tema Claro",
                    ThemeMode::Light => "Tema Escuro",
                };
                if Self::secondary_button(ui, p, theme_label, true).clicked() {
                    self.theme_mode = self.theme_mode.toggled();
                    self.theme_mode.save();
                }

                egui::Frame::NONE
                    .fill(p.os_badge_bg)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::symmetric(12, 5))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("SO: {}", self.os_version.display_name()))
                                .small()
                                .strong()
                                .color(p.os_badge_text),
                        );
                    });
            });
        });

        ui.add_space(10.0);

        egui::Frame::NONE
            .fill(p.bg_card)
            .stroke(Stroke::new(1.0_f32, p.border))
            .corner_radius(CornerRadius::same(18))
            .inner_margin(Margin::same(4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let tabs = [
                        (ActiveTab::Optimizations, "Otimizações do Sistema"),
                        (ActiveTab::Startup, "Inicialização"),
                        (ActiveTab::OemInfo, "Informações OEM"),
                        (ActiveTab::Programs, "Programas Essenciais"),
                    ];
                    for (tab, label) in tabs {
                        let active = self.active_tab == tab;
                        let btn = egui::Button::new(
                            RichText::new(label)
                                .color(if active {
                                    Color32::WHITE
                                } else {
                                    p.text_secondary
                                })
                                .strong(),
                        )
                        .fill(if active {
                            p.accent
                        } else {
                            Color32::TRANSPARENT
                        })
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(14))
                        .min_size(Vec2::new(0.0, 28.0));

                        if ui.add(btn).clicked() {
                            self.active_tab = tab;
                            self.status_message = None;
                        }
                    }
                });
            });
    }

    fn render_optimizations_tab(&mut self, ui: &mut egui::Ui) {
        let p = self.theme_mode.palette();

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new("Otimizações do Sistema")
                        .strong()
                        .size(16.0)
                        .color(p.text_primary),
                );
                ui.label(
                    RichText::new("Ative ou desative ajustes do Windows e salve em lote ao final.")
                        .small()
                        .color(p.text_secondary),
                );
            });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if Self::secondary_button(ui, p, "Desmarcar Tudo", true).clicked() {
                    for item in &mut self.items {
                        item.checked = false;
                    }
                    self.status_message = None;
                }
                if Self::secondary_button(ui, p, "Perfil Leve", true).clicked() {
                    for item in &mut self.items {
                        item.checked = true;
                    }
                    self.status_message = None;
                }
            });
        });

        ui.add_space(12.0);

        self.render_scope_card(
            ui,
            "Otimizações Comuns (Windows 10 e 11)",
            OptimizationScope::Common,
        );

        if self.os_version.is_win10() {
            self.render_scope_card(ui, "Exclusivos do Windows 10", OptimizationScope::Windows10);
        }

        if self.os_version.is_win11() {
            self.render_scope_card(ui, "Exclusivos do Windows 11", OptimizationScope::Windows11);
        }
    }

    fn render_scope_card(&mut self, ui: &mut egui::Ui, heading: &str, scope: OptimizationScope) {
        let p = self.theme_mode.palette();
        let indices: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(idx, item)| (item.scope == scope).then_some(idx))
            .collect();

        if indices.is_empty() {
            return;
        }

        egui::Frame::NONE
            .fill(p.bg_card)
            .stroke(Stroke::new(1.0_f32, p.border))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                ui.label(RichText::new(heading).strong().size(14.5).color(p.text_primary));
                ui.add_space(10.0);

                for (pos, &idx) in indices.iter().enumerate() {
                    let item = &mut self.items[idx];
                    let changed = item.checked != item.initial_state;
                    let friendly_desc = Self::friendly_description(item.id);
                    let tech_tooltip = item.description;

                    let row_fill = if item.checked {
                        p.selected_tint
                    } else {
                        p.bg_input
                    };
                    let row_border = if item.checked { p.accent } else { p.border };

                    egui::Frame::NONE
                        .fill(row_fill)
                        .stroke(Stroke::new(1.0_f32, row_border))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(12, 9))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut item.checked, "");

                                let text_budget = (ui.available_width() - 34.0).max(120.0);
                                ui.allocate_ui(Vec2::new(text_budget, 0.0), |ui| {
                                    ui.vertical(|ui| {
                                        let title = if changed {
                                            format!("{} *", item.title)
                                        } else {
                                            item.title.to_string()
                                        };
                                        if ui
                                            .add(
                                                Label::new(
                                                    RichText::new(title)
                                                        .strong()
                                                        .color(p.text_primary),
                                                )
                                                .sense(egui::Sense::click())
                                                .wrap(),
                                            )
                                            .clicked()
                                        {
                                            item.checked = !item.checked;
                                        }
                                        ui.add(
                                            Label::new(
                                                RichText::new(friendly_desc)
                                                    .small()
                                                    .color(p.text_secondary),
                                            )
                                            .wrap(),
                                        );
                                    });
                                });

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        Self::info_tooltip_badge(ui, p, tech_tooltip);
                                    },
                                );
                            });
                        });

                    if pos + 1 < indices.len() {
                        ui.add_space(8.0);
                    }
                }
            });
        ui.add_space(12.0);
    }

    /// Aba: Aplicativos na Inicialização do Windows.
    fn render_startup_tab(&mut self, ui: &mut egui::Ui) {
        let p = self.theme_mode.palette();

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new("Aplicativos na Inicialização")
                        .strong()
                        .size(16.0)
                        .color(p.text_primary),
                );
                ui.label(
                    RichText::new(
                        "Desmarque os aplicativos que não devem iniciar automaticamente com o Windows.",
                    )
                    .small()
                    .color(p.text_secondary),
                );
            });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if Self::secondary_button(ui, p, "Desativar Todos", true).clicked() {
                    for item in &mut self.startup_items {
                        item.enabled = false;
                    }
                    self.status_message = None;
                }
                if Self::secondary_button(ui, p, "Ativar Todos", true).clicked() {
                    for item in &mut self.startup_items {
                        item.enabled = true;
                    }
                    self.status_message = None;
                }
            });
        });

        ui.add_space(12.0);

        if self.startup_items.is_empty() {
            egui::Frame::NONE
                .fill(p.bg_card)
                .stroke(Stroke::new(1.0_f32, p.border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(18))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("Nenhum aplicativo encontrado nas chaves de inicialização.")
                            .color(p.text_secondary),
                    );
                });
            return;
        }

        egui::Frame::NONE
            .fill(p.bg_card)
            .stroke(Stroke::new(1.0_f32, p.border))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                let len = self.startup_items.len();
                for (pos, item) in self.startup_items.iter_mut().enumerate() {
                    let changed = item.enabled != item.initial_enabled;
                    let fill = if item.enabled {
                        p.selected_tint
                    } else {
                        p.bg_input
                    };
                    let border = if item.enabled { p.accent } else { p.border };

                    egui::Frame::NONE
                        .fill(fill)
                        .stroke(Stroke::new(1.0_f32, border))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(12, 9))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut item.enabled, "");

                                let text_budget = (ui.available_width() - 120.0).max(120.0);
                                ui.allocate_ui(Vec2::new(text_budget, 0.0), |ui| {
                                    ui.vertical(|ui| {
                                        let title = if changed {
                                            format!("{} *", item.name)
                                        } else {
                                            item.name.clone()
                                        };
                                        if ui
                                            .add(
                                                Label::new(
                                                    RichText::new(title)
                                                        .strong()
                                                        .color(p.text_primary),
                                                )
                                                .sense(egui::Sense::click())
                                                .wrap(),
                                            )
                                            .clicked()
                                        {
                                            item.enabled = !item.enabled;
                                        }
                                        ui.label(
                                            RichText::new(item.scope.label())
                                                .small()
                                                .color(p.text_secondary),
                                        );
                                    });
                                });

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        Self::info_tooltip_badge(
                                            ui,
                                            p,
                                            &format!("Comando: {}", item.command),
                                        );
                                        let (state_text, state_color) = if item.enabled {
                                            ("Ativo", p.status_ok)
                                        } else {
                                            ("Desativado", p.text_secondary)
                                        };
                                        ui.label(
                                            RichText::new(state_text).small().color(state_color),
                                        );
                                    },
                                );
                            });
                        });

                    if pos + 1 < len {
                        ui.add_space(8.0);
                    }
                }
            });
        ui.add_space(12.0);
    }

    fn render_oem_tab(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        self.sync_oem_preview_texture(ctx, false);
        let p = self.theme_mode.palette();

        ui.label(
            RichText::new("Informações do Sistema")
                .strong()
                .size(16.0)
                .color(p.text_primary),
        );
        ui.label(
            RichText::new("Personalize os dados de fabricante e suporte exibidos pelo Windows.")
                .small()
                .color(p.text_secondary),
        );
        ui.add_space(12.0);

        let avail_w = ui.available_width();
        let gap = 16.0_f32;

        if avail_w < 620.0 {
            self.render_oem_form_card(ctx, ui, avail_w);
            ui.add_space(12.0);
            self.render_oem_preview_card(ui, avail_w);
        } else {
            let preview_w = 240.0_f32;
            let form_w = (avail_w - preview_w - gap).max(260.0);
            egui::Grid::new("oem_two_col_grid")
                .num_columns(2)
                .spacing([gap, 0.0])
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        self.render_oem_form_card(ctx, ui, form_w);
                    });
                    ui.vertical(|ui| {
                        self.render_oem_preview_card(ui, preview_w);
                    });
                    ui.end_row();
                });
        }
    }

    fn render_oem_form_card(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, outer_w: f32) {
        let p = self.theme_mode.palette();
        let defaults = OemInfo::default();
        let inner_w = (outer_w - 30.0).max(160.0);

        egui::Frame::NONE
            .fill(p.bg_card)
            .stroke(Stroke::new(1.0_f32, p.border))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                ui.set_min_width(inner_w);
                ui.set_max_width(inner_w);

                let fields: [(&str, &mut String, &str); 5] = [
                    ("Fabricante", &mut self.oem_info.manufacturer, &defaults.manufacturer),
                    ("Modelo", &mut self.oem_info.model, &defaults.model),
                    (
                        "Telefone de Suporte",
                        &mut self.oem_info.support_phone,
                        &defaults.support_phone,
                    ),
                    (
                        "Horário de Atendimento",
                        &mut self.oem_info.support_hours,
                        &defaults.support_hours,
                    ),
                    ("Site", &mut self.oem_info.support_url, &defaults.support_url),
                ];

                for (label, value, hint) in fields {
                    ui.label(RichText::new(label).small().strong().color(p.text_primary));
                    ui.add_space(3.0);
                    ui.add(
                        egui::TextEdit::singleline(value)
                            .desired_width(inner_w)
                            .margin(Margin::symmetric(10, 7))
                            .hint_text(hint),
                    );
                    ui.add_space(8.0);
                }

                ui.label(RichText::new("Logo (.bmp)").small().strong().color(p.text_primary));
                ui.add_space(3.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if Self::secondary_button(ui, p, "Selecionar PNG/JPG...", true).clicked() {
                        if let Some(path) = pick_logo_image_file() {
                            match convert_and_install_logo(&path) {
                                Ok(dest_path) => {
                                    self.oem_info.logo = dest_path;
                                    self.sync_oem_preview_texture(ctx, true);
                                    self.show_success_modal(
                                        "Logo convertido",
                                        "Logo convertido para BMP 120×120 em C:\\Windows\\System32\\oemlogo.bmp.",
                                        Some("Clique em \"Salvar Informações OEM\" para gravar o caminho no Registro.".to_string()),
                                        false,
                                    );
                                }
                                Err(err) => {
                                    let sol = Self::suggest_solution(&err);
                                    self.show_error_modal("Erro ao converter logo", err, Some(sol), false);
                                }
                            }
                        }
                    }

                    let remaining = ui.available_width().max(80.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.oem_info.logo)
                            .desired_width(remaining)
                            .margin(Margin::symmetric(10, 7))
                            .hint_text(&defaults.logo),
                    );
                });
            });
    }

    fn render_oem_preview_card(&self, ui: &mut egui::Ui, outer_w: f32) {
        let p = self.theme_mode.palette();
        let inner_w = (outer_w - 30.0).max(150.0);

        egui::Frame::NONE
            .fill(p.bg_card)
            .stroke(Stroke::new(1.0_f32, p.border))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                ui.set_min_width(inner_w);
                ui.set_max_width(inner_w);

                ui.add(
                    Label::new(
                        RichText::new("Pré-visualização do Logo (120×120)")
                            .strong()
                            .size(14.0)
                            .color(p.text_primary),
                    )
                    .wrap(),
                );
                ui.add_space(16.0);

                ui.vertical_centered(|ui| {
                    egui::Frame::NONE
                        .fill(p.bg_input)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.set_min_size(Vec2::splat(136.0));
                            ui.set_max_size(Vec2::splat(136.0));

                            if let Some(tex) = &self.oem_preview_tex {
                                ui.image(egui::load::SizedTexture::new(
                                    tex.id(),
                                    Vec2::splat(120.0),
                                ));
                            } else {
                                ui.add_space(46.0);
                                ui.label(
                                    RichText::new("Sem logo\n(120×120)")
                                        .small()
                                        .color(p.text_secondary),
                                );
                            }
                        });
                });

                ui.add_space(16.0);
                ui.add(
                    Label::new(
                        RichText::new(
                            "Dica: Selecione um PNG/JPG para conversão automática para BMP 120×120. Campos em branco serão removidos do Registro.",
                        )
                        .small()
                        .color(p.text_secondary),
                    )
                    .wrap(),
                );
            });
    }

    fn render_programs_tab(&mut self, ui: &mut egui::Ui) {
        let p = self.theme_mode.palette();
        ui.label(
            RichText::new("Instalação de Programas Essenciais")
                .strong()
                .size(16.0)
                .color(p.text_primary),
        );
        ui.label(
            RichText::new("Selecione os aplicativos desejados para instalação silenciosa.")
                .small()
                .color(p.text_secondary),
        );
        ui.add_space(10.0);

        if !self.winget_available {
            let installing_winget = self.winget_install_rx.is_some();
            egui::Frame::NONE
                .fill(p.bg_card)
                .stroke(Stroke::new(1.0_f32, p.status_err))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.colored_label(p.status_err, "●");
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new("Winget não detectado neste sistema")
                                    .strong()
                                    .color(p.text_primary),
                            );
                            ui.label(
                                RichText::new("O winget é necessário para instalar aplicativos automaticamente.")
                                    .small()
                                    .color(p.text_secondary),
                            );
                        });

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let label = if installing_winget {
                                "Instalando Winget..."
                            } else {
                                "Instalar Winget"
                            };
                            if Self::primary_button(ui, p, label, !installing_winget).clicked() {
                                self.status_is_error = false;
                                self.status_message =
                                    Some("Baixando e instalando o winget...".to_string());
                                self.winget_install_rx = Some(start_winget_install());
                            }
                        });
                    });
                });
            ui.add_space(10.0);
        }

        self.render_program_category_card(ui, "Navegadores", ProgramCategory::Browsers);
        self.render_program_category_card(
            ui,
            "Utilitários e Produtividade",
            ProgramCategory::UtilitiesAndProductivity,
        );
    }

    fn render_program_category_card(
        &mut self,
        ui: &mut egui::Ui,
        heading: &str,
        category: ProgramCategory,
    ) {
        let p = self.theme_mode.palette();
        let is_installing = self.install_rx.is_some();
        let indices: Vec<usize> = self
            .programs
            .iter()
            .enumerate()
            .filter_map(|(idx, item)| (item.entry.category == category).then_some(idx))
            .collect();

        if indices.is_empty() {
            return;
        }

        egui::Frame::NONE
            .fill(p.bg_card)
            .stroke(Stroke::new(1.0_f32, p.border))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                ui.label(RichText::new(heading).strong().size(14.5).color(p.text_primary));
                ui.add_space(10.0);

                let cols = if ui.available_width() < 520.0 { 1 } else { 2 };

                for row in indices.chunks(cols) {
                    ui.columns(cols, |columns| {
                        for (col_idx, &prog_idx) in row.iter().enumerate() {
                            let col_ui = &mut columns[col_idx];
                            let item = &mut self.programs[prog_idx];
                            let fill = if item.selected {
                                p.selected_tint
                            } else {
                                p.bg_input
                            };
                            let border = if item.selected { p.accent } else { p.border };

                            egui::Frame::NONE
                                .fill(fill)
                                .stroke(Stroke::new(1.0_f32, border))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::same(10))
                                .show(col_ui, |ui| {
                                    ui.set_min_height(62.0);
                                    ui.horizontal(|ui| {
                                        ui.add_enabled(
                                            !is_installing,
                                            egui::Checkbox::new(&mut item.selected, ""),
                                        );

                                        if let Some(tex) =
                                            self.program_icons.get(item.entry.winget_id)
                                        {
                                            ui.image(egui::load::SizedTexture::new(
                                                tex.id(),
                                                Vec2::splat(24.0),
                                            ));
                                        }

                                        if ui
                                            .add(
                                                Label::new(
                                                    RichText::new(item.entry.name)
                                                        .strong()
                                                        .color(p.text_primary),
                                                )
                                                .sense(egui::Sense::click()),
                                            )
                                            .clicked()
                                            && !is_installing
                                        {
                                            item.selected = !item.selected;
                                        }

                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                Self::info_tooltip_badge(
                                                    ui,
                                                    p,
                                                    &format!("winget ID: {}", item.entry.winget_id),
                                                );

                                                match &item.state {
                                                    ProgramInstallState::Idle => {}
                                                    ProgramInstallState::Installing => {
                                                        ui.spinner();
                                                    }
                                                    ProgramInstallState::Installed => {
                                                        ui.label(
                                                            RichText::new("Instalado")
                                                                .small()
                                                                .color(p.status_ok),
                                                        );
                                                    }
                                                    ProgramInstallState::Failed(err) => {
                                                        ui.label(
                                                            RichText::new("Erro")
                                                                .small()
                                                                .color(p.status_err),
                                                        )
                                                        .on_hover_text(err);
                                                    }
                                                }
                                            },
                                        );
                                    });

                                    ui.add_space(4.0);
                                    ui.add(
                                        Label::new(
                                            RichText::new(item.entry.description)
                                                .small()
                                                .color(p.text_secondary),
                                        )
                                        .wrap(),
                                    );
                                });
                        }
                    });
                    ui.add_space(8.0);
                }
            });
        ui.add_space(12.0);
    }

    fn render_footer(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let p = self.theme_mode.palette();

        ui.horizontal(|ui| {
            let (dot_color, status_text) = if let Some(msg) = &self.status_message {
                (
                    if self.status_is_error {
                        p.status_err
                    } else {
                        p.status_ok
                    },
                    msg.clone(),
                )
            } else {
                match self.active_tab {
                    ActiveTab::Optimizations => (
                        p.status_ok,
                        format!(
                            "Pronto • {} otimizações selecionadas",
                            self.selected_optimizations_count()
                        ),
                    ),
                    ActiveTab::Startup => {
                        let active = self.startup_items.iter().filter(|s| s.enabled).count();
                        let disabled = self.startup_items.len().saturating_sub(active);
                        (
                            p.status_ok,
                            format!("{active} ativo(s) • {disabled} desativado(s)"),
                        )
                    }
                    ActiveTab::OemInfo => (p.text_secondary, "Pronto para editar OEM".to_string()),
                    ActiveTab::Programs => {
                        let count = self.programs.iter().filter(|pr| pr.selected).count();
                        (p.status_ok, format!("{count} programas selecionados"))
                    }
                }
            };

            ui.colored_label(dot_color, "●");
            ui.add(Label::new(RichText::new(status_text).small().color(p.text_secondary)).truncate());

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                match self.active_tab {
                    ActiveTab::Optimizations => {
                        let pending = self.pending_changes_count();
                        let save_text = if pending > 0 {
                            format!("Salvar / Aplicar Alterações ({pending})")
                        } else {
                            "Salvar / Aplicar Alterações".to_string()
                        };

                        if Self::primary_button(ui, p, &save_text, true).clicked() {
                            let summary = apply_pending_changes(&mut self.items);
                            if summary.errors.is_empty() {
                                if summary.applied_count == 0 {
                                    self.show_success_modal(
                                        "Nenhuma alteração pendente",
                                        "Todas as opções selecionadas já correspondem ao estado atual do Windows.",
                                        None,
                                        false,
                                    );
                                } else {
                                    self.needs_explorer_restart |= summary.needs_explorer_restart;
                                    let solution = if self.needs_explorer_restart {
                                        Some("Algumas alterações visuais exigem reiniciar o Windows Explorer para entrar em vigor.".to_string())
                                    } else {
                                        None
                                    };
                                    self.show_success_modal(
                                        "Otimizações aplicadas",
                                        format!(
                                            "{} alteração(ões) aplicada(s) com sucesso.",
                                            summary.applied_count
                                        ),
                                        solution,
                                        self.needs_explorer_restart,
                                    );
                                }
                            } else {
                                let err_text = summary.errors.join("\n");
                                let sol = Self::suggest_solution(&err_text);
                                self.show_error_modal(
                                    "Erro ao aplicar otimizações",
                                    format!(
                                        "Aplicado(s): {}. Falhas:\n{err_text}",
                                        summary.applied_count
                                    ),
                                    Some(sol),
                                    false,
                                );
                            }
                        }

                        if Self::secondary_button(ui, p, "Recarregar Estado", true).clicked() {
                            self.items = load_optimizations_for_os(self.os_version);
                            self.status_is_error = false;
                            self.status_message =
                                Some("Estado do Registro e pacotes recarregado.".to_string());
                        }

                        if self.needs_explorer_restart
                            && Self::secondary_button(ui, p, "Reiniciar Explorer", true).clicked()
                        {
                            let _ = run_powershell(
                                "Stop-Process -Name explorer -Force; Start-Process explorer.exe",
                            );
                            self.needs_explorer_restart = false;
                            self.show_success_modal(
                                "Explorer reiniciado",
                                "O Windows Explorer foi reiniciado com sucesso.",
                                None,
                                false,
                            );
                        }
                    }
                    ActiveTab::Startup => {
                        let pending = self
                            .startup_items
                            .iter()
                            .filter(|s| s.enabled != s.initial_enabled)
                            .count();
                        let save_text = if pending > 0 {
                            format!("Salvar Alterações ({pending})")
                        } else {
                            "Salvar Alterações".to_string()
                        };

                        if Self::primary_button(ui, p, &save_text, true).clicked() {
                            match apply_startup_changes(&mut self.startup_items) {
                                Ok(0) => {
                                    self.show_success_modal(
                                        "Nenhuma alteração pendente",
                                        "Todos os aplicativos já estão no estado configurado.",
                                        None,
                                        false,
                                    );
                                }
                                Ok(count) => {
                                    self.show_success_modal(
                                        "Inicialização atualizada",
                                        format!(
                                            "{count} aplicativo(s) atualizado(s) na inicialização do Windows."
                                        ),
                                        None,
                                        false,
                                    );
                                }
                                Err(err) => {
                                    let sol = Self::suggest_solution(&err);
                                    self.show_error_modal(
                                        "Erro ao atualizar inicialização",
                                        err,
                                        Some(sol),
                                        false,
                                    );
                                }
                            }
                        }

                        if Self::secondary_button(ui, p, "Recarregar", true).clicked() {
                            self.startup_items = load_startup_items();
                            self.status_is_error = false;
                            self.status_message =
                                Some("Lista de inicialização recarregada.".to_string());
                        }
                    }
                    ActiveTab::OemInfo => {
                        if Self::primary_button(ui, p, "Salvar Informações OEM", true).clicked() {
                            self.oem_info.support_phone =
                                format_br_phone(&self.oem_info.support_phone);

                            let trimmed_logo = self.oem_info.logo.trim().to_string();
                            let lower = trimmed_logo.to_lowercase();
                            let mut logo_err: Option<String> = None;
                            if lower.ends_with(".png")
                                || lower.ends_with(".jpg")
                                || lower.ends_with(".jpeg")
                            {
                                match convert_and_install_logo(Path::new(&trimmed_logo)) {
                                    Ok(dest_path) => {
                                        self.oem_info.logo = dest_path;
                                        self.sync_oem_preview_texture(ctx, true);
                                    }
                                    Err(err) => logo_err = Some(err),
                                }
                            }

                            if let Some(err) = logo_err {
                                let sol = Self::suggest_solution(&err);
                                self.show_error_modal("Erro ao converter logo", err, Some(sol), false);
                            } else {
                                match self.oem_info.save_to_registry() {
                                    Ok(()) => {
                                        self.show_success_modal(
                                            "Informações OEM salvas",
                                            "As informações OEM foram gravadas no Registro do Windows com sucesso.",
                                            None,
                                            false,
                                        );
                                    }
                                    Err(err) => {
                                        let sol = Self::suggest_solution(&err);
                                        self.show_error_modal("Erro ao salvar OEM", err, Some(sol), false);
                                    }
                                }
                            }
                        }

                        if Self::secondary_button(ui, p, "Recarregar", true).clicked() {
                            self.oem_info = OemInfo::load_from_registry();
                            self.sync_oem_preview_texture(ctx, true);
                            self.status_is_error = false;
                            self.status_message =
                                Some("Informações OEM recarregadas do Registro.".to_string());
                        }

                        if Self::secondary_button(ui, p, "Limpar / Remover", true).clicked() {
                            match self.oem_info.clear_from_registry() {
                                Ok(()) => {
                                    self.sync_oem_preview_texture(ctx, true);
                                    self.show_success_modal(
                                        "Informações OEM removidas",
                                        "Todas as chaves OEM foram removidas do Registro.",
                                        None,
                                        false,
                                    );
                                }
                                Err(err) => {
                                    let sol = Self::suggest_solution(&err);
                                    self.show_error_modal("Erro ao remover OEM", err, Some(sol), false);
                                }
                            }
                        }

                        if Self::secondary_button(ui, p, "Preencher Padrão Iryon", true).clicked()
                        {
                            self.oem_info = OemInfo::default();
                            self.sync_oem_preview_texture(ctx, true);
                            self.status_is_error = false;
                            self.status_message = Some(
                                "Padrão Iryon preenchido. Clique em Salvar para aplicar."
                                    .to_string(),
                            );
                        }
                    }
                    ActiveTab::Programs => {
                        let is_installing =
                            self.install_rx.is_some() || self.winget_install_rx.is_some();
                        let selected_count = self.programs.iter().filter(|pr| pr.selected).count();

                        let install_text = if self.winget_install_rx.is_some() {
                            "Instalando Winget...".to_string()
                        } else if self.install_rx.is_some() {
                            "Instalando...".to_string()
                        } else {
                            format!("Instalar Selecionados ({selected_count})")
                        };

                        if Self::primary_button(
                            ui,
                            p,
                            &install_text,
                            !is_installing && selected_count > 0,
                        )
                        .clicked()
                        {
                            self.winget_available = is_winget_available();
                            if !self.winget_available {
                                self.show_error_modal(
                                    "Winget não encontrado",
                                    "O gerenciador de pacotes winget.exe não está instalado ou não está disponível no PATH.",
                                    Some("Clique em \"Instalar Winget\" abaixo para baixar e registrar automaticamente o Instalador de Aplicativo oficial da Microsoft.".to_string()),
                                    true,
                                );
                            } else {
                                let entries: Vec<_> = self
                                    .programs
                                    .iter()
                                    .filter(|pr| pr.selected)
                                    .map(|pr| pr.entry)
                                    .collect();
                                self.install_rx = Some(start_batch_install(entries));
                            }
                        }

                        if Self::secondary_button(ui, p, "Selecionar Todos", !is_installing)
                            .clicked()
                        {
                            for pr in &mut self.programs {
                                pr.selected = true;
                            }
                        }

                        if Self::secondary_button(ui, p, "Limpar Seleção", !is_installing)
                            .clicked()
                        {
                            for pr in &mut self.programs {
                                pr.selected = false;
                            }
                        }
                    }
                }
            });
        });
    }
}

impl eframe::App for IryonApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.sync_theme_and_textures(ctx);
        self.poll_install_events(ctx);

        let p = self.theme_mode.palette();

        egui::TopBottomPanel::top("header_panel")
            .frame(
                egui::Frame::NONE
                    .fill(p.bg_main)
                    .inner_margin(Margin::symmetric(18, 12)),
            )
            .show_separator_line(true)
            .show(ctx, |ui| {
                self.render_header(ui);
            });

        egui::TopBottomPanel::bottom("footer_panel")
            .frame(
                egui::Frame::NONE
                    .fill(p.bg_main)
                    .inner_margin(Margin::symmetric(18, 12)),
            )
            .show_separator_line(true)
            .show(ctx, |ui| {
                self.render_footer(ctx, ui);
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(p.bg_main)
                    .inner_margin(Margin::symmetric(18, 14)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.active_tab {
                        ActiveTab::Optimizations => self.render_optimizations_tab(ui),
                        ActiveTab::Startup => self.render_startup_tab(ui),
                        ActiveTab::OemInfo => self.render_oem_tab(ctx, ui),
                        ActiveTab::Programs => self.render_programs_tab(ui),
                    });
            });

        self.render_feedback_modal(ctx);
    }
}

impl IryonApp {
    /// Renderiza o modal centralizado de feedback (sucesso/erro + possível solução).
    fn render_feedback_modal(&mut self, ctx: &egui::Context) {
        let Some(modal) = self.feedback_modal.clone() else {
            return;
        };

        let p = self.theme_mode.palette();
        let mut close_modal = false;
        let mut trigger_restart_explorer = false;
        let mut trigger_install_winget = false;

        egui::Area::new(egui::Id::new("modal_backdrop"))
            .order(egui::Order::Middle)
            .fixed_pos(egui::Pos2::ZERO)
            .show(ctx, |ui| {
                let rect = ctx.screen_rect();
                ui.allocate_rect(rect, egui::Sense::click());
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(0, 0, 0, 140),
                );
            });

        egui::Window::new("feedback_modal_win")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(440.0, 0.0))
            .order(egui::Order::Foreground)
            .frame(
                egui::Frame::NONE
                    .fill(p.bg_card)
                    .stroke(Stroke::new(
                        1.5_f32,
                        if modal.is_error {
                            p.status_err
                        } else {
                            p.accent
                        },
                    ))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(18)),
            )
            .show(ctx, |ui| {
                let badge_color = if modal.is_error {
                    p.status_err
                } else {
                    p.status_ok
                };

                ui.horizontal(|ui| {
                    ui.colored_label(badge_color, "●");
                    ui.label(
                        RichText::new(&modal.title)
                            .strong()
                            .size(16.0)
                            .color(p.text_primary),
                    );
                });

                ui.add_space(10.0);
                ui.add(
                    Label::new(RichText::new(&modal.message).color(p.text_primary)).wrap(),
                );

                if let Some(solution) = &modal.solution {
                    ui.add_space(12.0);
                    egui::Frame::NONE
                        .fill(p.bg_input)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new("Possível solução:")
                                    .small()
                                    .strong()
                                    .color(p.text_primary),
                            );
                            ui.add_space(3.0);
                            ui.add(
                                Label::new(
                                    RichText::new(solution)
                                        .small()
                                        .color(p.text_secondary),
                                )
                                .wrap(),
                            );
                        });
                }

                ui.add_space(16.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if Self::primary_button(ui, p, "Fechar", true).clicked() {
                        close_modal = true;
                    }
                    if modal.offer_restart_explorer
                        && Self::secondary_button(ui, p, "Reiniciar Explorer Agora", true)
                            .clicked()
                    {
                        trigger_restart_explorer = true;
                        close_modal = true;
                    }
                    if modal.offer_install_winget
                        && Self::secondary_button(ui, p, "Instalar Winget", true).clicked()
                    {
                        trigger_install_winget = true;
                        close_modal = true;
                    }
                });
            });

        if close_modal {
            self.feedback_modal = None;
        }
        if trigger_restart_explorer {
            let _ = run_powershell("Stop-Process -Name explorer -Force; Start-Process explorer.exe");
            self.needs_explorer_restart = false;
            self.status_is_error = false;
            self.status_message = Some("Windows Explorer reiniciado com sucesso.".to_string());
        }
        if trigger_install_winget {
            self.status_is_error = false;
            self.status_message = Some("Baixando e instalando o winget...".to_string());
            self.winget_install_rx = Some(start_winget_install());
        }
    }
}
