//! Interface de terminal interativa (TUI) do **Iryon Setup** usando `ratatui` + `crossterm`.
//!
//! Funciona 100% no console nativo do Windows sem dependência de GPU, DirectX,
//! Vulkan ou OpenGL, mantendo suporte completo a teclado, mouse e temas Claro/Escuro.

use std::io::{self, Stdout};
use std::path::Path;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind, MouseButton,
    MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen, SetTitle,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap,
};
use ratatui::{Frame, Terminal};

use crate::oem::{convert_and_install_logo, format_br_phone, pick_logo_image_file, OemInfo};
use crate::optimizations::{
    apply_pending_changes, load_optimizations_for_os, OptimizationId, OptimizationItem,
    OptimizationScope,
};
use crate::os::WindowsVersion;
use crate::programs::{
    is_winget_available, load_essential_programs, start_batch_install, start_winget_install,
    InstallProgressEvent, ProgramCategory, ProgramInstallState, ProgramItem,
};
use crate::startup::{apply_startup_changes, load_startup_items, StartupItem};
use crate::system::powershell::run_powershell;
use crate::system::registry::{read_string, write_string, RegRoot};

const THEME_REG_SUBKEY: &str = r"Software\IryonSetup";
const THEME_REG_VALUE: &str = "Theme";

/// Garante restauração limpa do terminal mesmo em caso de erro ou saída antecipada.
struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), DisableMouseCapture, LeaveAlternateScreen);
    }
}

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

    fn label(self) -> &'static str {
        match self {
            Self::Dark => "Escuro",
            Self::Light => "Claro",
        }
    }

    fn palette(self) -> ThemePalette {
        match self {
            Self::Dark => ThemePalette {
                bg: Color::Rgb(24, 28, 34),
                surface: Color::Rgb(34, 40, 49),
                fg: Color::Rgb(241, 245, 249),
                fg_muted: Color::Rgb(148, 163, 184),
                accent: Color::Rgb(56, 189, 248),
                accent_fg: Color::Rgb(15, 23, 42),
                border: Color::Rgb(71, 85, 105),
                ok: Color::Rgb(74, 222, 128),
                err: Color::Rgb(248, 113, 113),
                warn: Color::Rgb(250, 204, 21),
                highlight_bg: Color::Rgb(30, 58, 76),
            },
            Self::Light => ThemePalette {
                bg: Color::Rgb(243, 244, 246),
                surface: Color::Rgb(255, 255, 255),
                fg: Color::Rgb(17, 24, 39),
                fg_muted: Color::Rgb(75, 85, 99),
                accent: Color::Rgb(14, 116, 144),
                accent_fg: Color::Rgb(255, 255, 255),
                border: Color::Rgb(156, 163, 175),
                ok: Color::Rgb(21, 128, 61),
                err: Color::Rgb(185, 28, 28),
                warn: Color::Rgb(161, 98, 7),
                highlight_bg: Color::Rgb(224, 242, 254),
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct ThemePalette {
    bg: Color,
    surface: Color,
    fg: Color,
    fg_muted: Color,
    accent: Color,
    accent_fg: Color,
    border: Color,
    ok: Color,
    err: Color,
    warn: Color,
    highlight_bg: Color,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Optimizations,
    Startup,
    OemInfo,
    Programs,
}

impl ActiveTab {
    const ALL: [Self; 4] = [
        Self::Optimizations,
        Self::Startup,
        Self::OemInfo,
        Self::Programs,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Optimizations => "[1] Otimizações",
            Self::Startup => "[2] Inicialização",
            Self::OemInfo => "[3] Informações OEM",
            Self::Programs => "[4] Programas",
        }
    }

    fn next(self) -> Self {
        match self {
            Self::Optimizations => Self::Startup,
            Self::Startup => Self::OemInfo,
            Self::OemInfo => Self::Programs,
            Self::Programs => Self::Optimizations,
        }
    }

    fn prev(self) -> Self {
        match self {
            Self::Optimizations => Self::Programs,
            Self::Startup => Self::Optimizations,
            Self::OemInfo => Self::Startup,
            Self::Programs => Self::OemInfo,
        }
    }
}

#[derive(Debug, Clone)]
struct FeedbackModal {
    is_error: bool,
    title: String,
    message: String,
    solution: Option<String>,
    offer_restart_explorer: bool,
    offer_install_winget: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActionId {
    ToggleTheme,
    OptLightProfile,
    OptUncheckAll,
    OptReload,
    OptApply,
    RestartExplorer,
    StartupReload,
    StartupApply,
    OemBrowseLogo,
    OemDefaults,
    OemClear,
    OemReload,
    OemSave,
    ProgSelectAll,
    ProgClearAll,
    ProgInstall,
    ProgInstallWinget,
    ModalClose,
    ModalAction,
}

#[derive(Default)]
struct HitMap {
    theme_btn: Option<Rect>,
    tabs: Vec<(Rect, ActiveTab)>,
    list_area: Option<Rect>,
    list_offset: usize,
    oem_fields: Vec<(Rect, usize)>,
    buttons: Vec<(Rect, ActionId)>,
}

struct TuiApp {
    os_version: WindowsVersion,
    items: Vec<OptimizationItem>,
    opt_selected: usize,
    opt_state: ListState,

    startup_items: Vec<StartupItem>,
    startup_selected: usize,
    startup_state: ListState,

    oem_info: OemInfo,
    oem_selected: usize,
    oem_editing: bool,

    programs: Vec<ProgramItem>,
    prog_selected: usize,
    prog_state: ListState,
    install_rx: Option<Receiver<InstallProgressEvent>>,
    winget_available: bool,
    winget_install_rx: Option<Receiver<Result<(), String>>>,

    feedback_modal: Option<FeedbackModal>,
    active_tab: ActiveTab,
    theme_mode: ThemeMode,
    status_message: Option<String>,
    status_is_error: bool,
    needs_explorer_restart: bool,
    should_quit: bool,
    hit_map: HitMap,
}

impl TuiApp {
    fn new(os_version: WindowsVersion) -> Self {
        let items = load_optimizations_for_os(os_version);
        let startup_items = load_startup_items();
        let oem_info = OemInfo::load_from_registry();
        let programs = load_essential_programs();
        let theme_mode = ThemeMode::load();
        let winget_available = is_winget_available();

        let mut opt_state = ListState::default();
        if !items.is_empty() {
            opt_state.select(Some(0));
        }

        let mut startup_state = ListState::default();
        if !startup_items.is_empty() {
            startup_state.select(Some(0));
        }

        let mut prog_state = ListState::default();
        if !programs.is_empty() {
            prog_state.select(Some(0));
        }

        Self {
            os_version,
            items,
            opt_selected: 0,
            opt_state,
            startup_items,
            startup_selected: 0,
            startup_state,
            oem_info,
            oem_selected: 0,
            oem_editing: false,
            programs,
            prog_selected: 0,
            prog_state,
            install_rx: None,
            winget_available,
            winget_install_rx: None,
            feedback_modal: None,
            active_tab: ActiveTab::Optimizations,
            theme_mode,
            status_message: None,
            status_is_error: false,
            needs_explorer_restart: false,
            should_quit: false,
            hit_map: HitMap::default(),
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
        if lower.contains("acesso negado")
            || lower.contains("access is denied")
            || lower.contains("os error 5")
        {
            "Verifique se o antivírus ou política do Windows não está bloqueando a gravação no Registro ou pasta do sistema.".to_string()
        } else if lower.contains("0x80073cf3")
            || lower.contains("dependenc")
            || lower.contains("ui.xaml")
            || lower.contains("vclibs")
        {
            "Falta uma dependência do App Installer (VCLibs / UI.Xaml). Tente novamente com internet ativa ou atualize o \"Instalador de Aplicativo\" pela Microsoft Store.".to_string()
        } else if lower.contains("winget")
            || lower.contains("appinstaller")
            || lower.contains("desktopappinstaller")
        {
            "Tente instalar novamente com conexão à internet ativa ou abra a Microsoft Store e instale/atualize o \"Instalador de Aplicativo\".".to_string()
        } else if lower.contains("network")
            || lower.contains("rede")
            || lower.contains("resolve")
            || lower.contains("http")
            || lower.contains("connection")
        {
            "Verifique sua conexão com a internet, proxy ou firewall e tente novamente.".to_string()
        } else if lower.contains("imagem")
            || lower.contains("bmp")
            || lower.contains("png")
            || lower.contains("jpg")
        {
            "Verifique se o arquivo de imagem existe, não está corrompido e está no formato PNG, JPG ou BMP.".to_string()
        } else {
            "Tente recarregar o estado e repetir a operação. Se o problema persistir, verifique os detalhes da mensagem acima.".to_string()
        }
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

    fn scope_tag(scope: OptimizationScope) -> &'static str {
        match scope {
            OptimizationScope::Common => "Comum",
            OptimizationScope::Windows10 => "Win10",
            OptimizationScope::Windows11 => "Win11",
        }
    }

    fn pending_changes_count(&self) -> usize {
        self.items
            .iter()
            .filter(|item| item.checked != item.initial_state)
            .count()
    }

    fn poll_install_events(&mut self) {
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
                    format!("{success_count} programa(s) instalado(s)/atualizado(s) com sucesso."),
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
                    Some("Selecione o aplicativo com erro para ver o detalhe, verifique sua conexão com a internet e tente novamente.".to_string()),
                    false,
                );
            }
        }

        let mut winget_done = None;
        if let Some(rx) = &self.winget_install_rx {
            if let Ok(res) = rx.try_recv() {
                winget_done = Some(res);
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

    fn current_oem_field_mut(&mut self) -> &mut String {
        match self.oem_selected {
            0 => &mut self.oem_info.manufacturer,
            1 => &mut self.oem_info.model,
            2 => &mut self.oem_info.support_phone,
            3 => &mut self.oem_info.support_hours,
            4 => &mut self.oem_info.support_url,
            _ => &mut self.oem_info.logo,
        }
    }

    fn finish_oem_edit(&mut self) {
        if self.oem_editing && self.oem_selected == 2 {
            self.oem_info.support_phone = format_br_phone(&self.oem_info.support_phone);
        }
        self.oem_editing = false;
    }

    fn trigger_action(&mut self, action: ActionId) {
        match action {
            ActionId::ToggleTheme => {
                self.theme_mode = self.theme_mode.toggled();
                self.theme_mode.save();
            }
            ActionId::OptLightProfile => {
                for item in &mut self.items {
                    item.checked = true;
                }
                self.status_is_error = false;
                self.status_message = Some("Perfil Leve marcado. Pressione Aplicar para salvar.".to_string());
            }
            ActionId::OptUncheckAll => {
                for item in &mut self.items {
                    item.checked = false;
                }
                self.status_is_error = false;
                self.status_message = Some("Todas as otimizações desmarcadas.".to_string());
            }
            ActionId::OptReload => {
                self.items = load_optimizations_for_os(self.os_version);
                self.opt_selected = self.opt_selected.min(self.items.len().saturating_sub(1));
                self.opt_state.select((!self.items.is_empty()).then_some(self.opt_selected));
                self.status_is_error = false;
                self.status_message = Some("Estado do Registro e pacotes recarregado.".to_string());
            }
            ActionId::OptApply => {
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
                            format!("{} alteração(ões) aplicada(s) com sucesso.", summary.applied_count),
                            solution,
                            self.needs_explorer_restart,
                        );
                    }
                } else {
                    let err_text = summary.errors.join("\n");
                    let sol = Self::suggest_solution(&err_text);
                    self.show_error_modal(
                        "Erro ao aplicar otimizações",
                        format!("Aplicado(s): {}. Falhas:\n{err_text}", summary.applied_count),
                        Some(sol),
                        false,
                    );
                }
            }
            ActionId::RestartExplorer => {
                let _ = run_powershell("Stop-Process -Name explorer -Force; Start-Process explorer.exe");
                self.needs_explorer_restart = false;
                self.show_success_modal(
                    "Explorer reiniciado",
                    "O Windows Explorer foi reiniciado com sucesso.",
                    None,
                    false,
                );
            }
            ActionId::StartupReload => {
                self.startup_items = load_startup_items();
                self.startup_selected = self.startup_selected.min(self.startup_items.len().saturating_sub(1));
                self.startup_state.select((!self.startup_items.is_empty()).then_some(self.startup_selected));
                self.status_is_error = false;
                self.status_message = Some("Lista de inicialização recarregada.".to_string());
            }
            ActionId::StartupApply => match apply_startup_changes(&mut self.startup_items) {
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
                        format!("{count} aplicativo(s) atualizado(s) na inicialização do Windows."),
                        None,
                        false,
                    );
                }
                Err(err) => {
                    let sol = Self::suggest_solution(&err);
                    self.show_error_modal("Erro ao atualizar inicialização", err, Some(sol), false);
                }
            },
            ActionId::OemBrowseLogo => {
                self.finish_oem_edit();
                if let Some(path) = pick_logo_image_file() {
                    self.oem_info.logo = path.to_string_lossy().to_string();
                    self.status_is_error = false;
                    self.status_message = Some("Logo selecionada. Clique em Salvar para converter e aplicar.".to_string());
                }
            }
            ActionId::OemDefaults => {
                self.finish_oem_edit();
                self.oem_info = OemInfo::default();
                self.status_is_error = false;
                self.status_message = Some("Padrão Iryon preenchido. Clique em Salvar para aplicar.".to_string());
            }
            ActionId::OemClear => {
                self.finish_oem_edit();
                match self.oem_info.clear_from_registry() {
                    Ok(()) => {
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
            ActionId::OemReload => {
                self.finish_oem_edit();
                self.oem_info = OemInfo::load_from_registry();
                self.status_is_error = false;
                self.status_message = Some("Informações OEM recarregadas do Registro.".to_string());
            }
            ActionId::OemSave => {
                self.finish_oem_edit();
                self.oem_info.support_phone = format_br_phone(&self.oem_info.support_phone);

                let trimmed_logo = self.oem_info.logo.trim().to_string();
                let lower = trimmed_logo.to_lowercase();
                let mut logo_err: Option<String> = None;
                if lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
                    match convert_and_install_logo(Path::new(&trimmed_logo)) {
                        Ok(dest_path) => self.oem_info.logo = dest_path,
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
            ActionId::ProgSelectAll => {
                if self.install_rx.is_none() && self.winget_install_rx.is_none() {
                    for pr in &mut self.programs {
                        pr.selected = true;
                    }
                }
            }
            ActionId::ProgClearAll => {
                if self.install_rx.is_none() && self.winget_install_rx.is_none() {
                    for pr in &mut self.programs {
                        pr.selected = false;
                    }
                }
            }
            ActionId::ProgInstall => {
                if self.install_rx.is_some() || self.winget_install_rx.is_some() {
                    return;
                }
                let selected_count = self.programs.iter().filter(|pr| pr.selected).count();
                if selected_count == 0 {
                    return;
                }
                self.winget_available = is_winget_available();
                if !self.winget_available {
                    self.show_error_modal(
                        "Winget não encontrado",
                        "O gerenciador de pacotes winget.exe não está instalado ou não está disponível no PATH.",
                        Some("Pressione Instalar Winget para baixar e registrar automaticamente o Instalador de Aplicativo oficial da Microsoft.".to_string()),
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
            ActionId::ProgInstallWinget => {
                if self.winget_install_rx.is_none() && self.install_rx.is_none() {
                    self.feedback_modal = None;
                    self.status_is_error = false;
                    self.status_message =
                        Some("Baixando e instalando o Winget (App Installer) + dependências...".to_string());
                    self.winget_install_rx = Some(start_winget_install());
                }
            }
            ActionId::ModalClose => {
                self.feedback_modal = None;
            }
            ActionId::ModalAction => {
                if let Some(modal) = self.feedback_modal.clone() {
                    self.feedback_modal = None;
                    if modal.offer_restart_explorer {
                        self.trigger_action(ActionId::RestartExplorer);
                    } else if modal.offer_install_winget {
                        self.trigger_action(ActionId::ProgInstallWinget);
                    }
                }
            }
        }
    }

    fn move_selection(&mut self, delta: isize) {
        match self.active_tab {
            ActiveTab::Optimizations => {
                if self.items.is_empty() {
                    return;
                }
                let next = (self.opt_selected as isize + delta).clamp(0, self.items.len() as isize - 1) as usize;
                self.opt_selected = next;
                self.opt_state.select(Some(next));
            }
            ActiveTab::Startup => {
                if self.startup_items.is_empty() {
                    return;
                }
                let next = (self.startup_selected as isize + delta)
                    .clamp(0, self.startup_items.len() as isize - 1) as usize;
                self.startup_selected = next;
                self.startup_state.select(Some(next));
            }
            ActiveTab::OemInfo => {
                self.finish_oem_edit();
                let next = (self.oem_selected as isize + delta).clamp(0, 5) as usize;
                self.oem_selected = next;
            }
            ActiveTab::Programs => {
                if self.programs.is_empty() {
                    return;
                }
                let next = (self.prog_selected as isize + delta)
                    .clamp(0, self.programs.len() as isize - 1) as usize;
                self.prog_selected = next;
                self.prog_state.select(Some(next));
            }
        }
    }

    fn toggle_current_item(&mut self) {
        match self.active_tab {
            ActiveTab::Optimizations => {
                if let Some(item) = self.items.get_mut(self.opt_selected) {
                    item.checked = !item.checked;
                }
            }
            ActiveTab::Startup => {
                if let Some(item) = self.startup_items.get_mut(self.startup_selected) {
                    item.enabled = !item.enabled;
                }
            }
            ActiveTab::OemInfo => {
                if self.oem_selected == 5 {
                    self.trigger_action(ActionId::OemBrowseLogo);
                } else {
                    self.oem_editing = !self.oem_editing;
                    if !self.oem_editing && self.oem_selected == 2 {
                        self.oem_info.support_phone = format_br_phone(&self.oem_info.support_phone);
                    }
                }
            }
            ActiveTab::Programs => {
                if self.install_rx.is_none() && self.winget_install_rx.is_none() {
                    if let Some(pr) = self.programs.get_mut(self.prog_selected) {
                        pr.selected = !pr.selected;
                    }
                }
            }
        }
    }

    fn handle_key(&mut self, code: KeyCode) {
        if let Some(modal) = self.feedback_modal.clone() {
            match code {
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char(' ') => {
                    self.feedback_modal = None;
                }
                KeyCode::Char('e') | KeyCode::Char('E') if modal.offer_restart_explorer => {
                    self.trigger_action(ActionId::ModalAction);
                }
                KeyCode::Char('w') | KeyCode::Char('W') if modal.offer_install_winget => {
                    self.trigger_action(ActionId::ModalAction);
                }
                _ => {}
            }
            return;
        }

        // Modo de edição de texto na aba OEM
        if self.active_tab == ActiveTab::OemInfo && self.oem_editing {
            match code {
                KeyCode::Esc | KeyCode::Enter => self.finish_oem_edit(),
                KeyCode::Tab => {
                    self.finish_oem_edit();
                    self.oem_selected = (self.oem_selected + 1) % 6;
                }
                KeyCode::Backspace => {
                    self.current_oem_field_mut().pop();
                }
                KeyCode::Char(c) => {
                    self.current_oem_field_mut().push(c);
                }
                _ => {}
            }
            return;
        }

        match code {
            KeyCode::Char('q') | KeyCode::Char('Q') | KeyCode::Esc => {
                self.should_quit = true;
            }
            KeyCode::Char('1') => self.active_tab = ActiveTab::Optimizations,
            KeyCode::Char('2') => self.active_tab = ActiveTab::Startup,
            KeyCode::Char('3') => self.active_tab = ActiveTab::OemInfo,
            KeyCode::Char('4') => self.active_tab = ActiveTab::Programs,
            KeyCode::Right | KeyCode::Tab => self.active_tab = self.active_tab.next(),
            KeyCode::Left | KeyCode::BackTab => self.active_tab = self.active_tab.prev(),
            KeyCode::Up | KeyCode::Char('k') => self.move_selection(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_selection(1),
            KeyCode::PageUp => self.move_selection(-5),
            KeyCode::PageDown => self.move_selection(5),
            KeyCode::Char('t') | KeyCode::Char('T') => self.trigger_action(ActionId::ToggleTheme),
            KeyCode::Char(' ') => self.toggle_current_item(),
            KeyCode::Enter => match self.active_tab {
                ActiveTab::Optimizations => self.trigger_action(ActionId::OptApply),
                ActiveTab::Startup => self.trigger_action(ActionId::StartupApply),
                ActiveTab::OemInfo => self.toggle_current_item(),
                ActiveTab::Programs => self.trigger_action(ActionId::ProgInstall),
            },
            KeyCode::Char('a') | KeyCode::Char('A') => match self.active_tab {
                ActiveTab::Optimizations => self.trigger_action(ActionId::OptApply),
                ActiveTab::Startup => self.trigger_action(ActionId::StartupApply),
                ActiveTab::Programs => self.trigger_action(ActionId::ProgSelectAll),
                ActiveTab::OemInfo => {}
            },
            KeyCode::Char('r') | KeyCode::Char('R') => match self.active_tab {
                ActiveTab::Optimizations => self.trigger_action(ActionId::OptReload),
                ActiveTab::Startup => self.trigger_action(ActionId::StartupReload),
                ActiveTab::OemInfo => self.trigger_action(ActionId::OemReload),
                ActiveTab::Programs => {}
            },
            KeyCode::Char('l') | KeyCode::Char('L') => match self.active_tab {
                ActiveTab::Optimizations => self.trigger_action(ActionId::OptLightProfile),
                ActiveTab::OemInfo => self.trigger_action(ActionId::OemBrowseLogo),
                _ => {}
            },
            KeyCode::Char('d') | KeyCode::Char('D') => match self.active_tab {
                ActiveTab::Optimizations => self.trigger_action(ActionId::OptUncheckAll),
                ActiveTab::Programs => self.trigger_action(ActionId::ProgClearAll),
                _ => {}
            },
            KeyCode::Char('e') | KeyCode::Char('E') => {
                if self.active_tab == ActiveTab::Optimizations && self.needs_explorer_restart {
                    self.trigger_action(ActionId::RestartExplorer);
                } else if self.active_tab == ActiveTab::OemInfo {
                    self.oem_editing = true;
                }
            }
            KeyCode::Char('s') | KeyCode::Char('S') if self.active_tab == ActiveTab::OemInfo => {
                self.trigger_action(ActionId::OemSave);
            }
            KeyCode::Char('p') | KeyCode::Char('P') if self.active_tab == ActiveTab::OemInfo => {
                self.trigger_action(ActionId::OemDefaults);
            }
            KeyCode::Char('x') | KeyCode::Char('X') if self.active_tab == ActiveTab::OemInfo => {
                self.trigger_action(ActionId::OemClear);
            }
            KeyCode::Char('i') | KeyCode::Char('I') if self.active_tab == ActiveTab::Programs => {
                self.trigger_action(ActionId::ProgInstall);
            }
            KeyCode::Char('w') | KeyCode::Char('W') if self.active_tab == ActiveTab::Programs => {
                self.trigger_action(ActionId::ProgInstallWinget);
            }
            _ => {}
        }
    }

    fn handle_mouse(&mut self, kind: MouseEventKind, col: u16, row: u16) {
        let point = Rect::new(col, row, 1, 1);
        let contains = |r: Rect| {
            point.x >= r.x
                && point.x < r.x.saturating_add(r.width)
                && point.y >= r.y
                && point.y < r.y.saturating_add(r.height)
        };

        match kind {
            MouseEventKind::ScrollUp => {
                if self.feedback_modal.is_none() {
                    self.move_selection(-1);
                }
            }
            MouseEventKind::ScrollDown => {
                if self.feedback_modal.is_none() {
                    self.move_selection(1);
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                // Botões (incluindo botões do modal se aberto)
                for (rect, action) in self.hit_map.buttons.clone() {
                    if contains(rect) {
                        self.trigger_action(action);
                        return;
                    }
                }

                if self.feedback_modal.is_some() {
                    return;
                }

                if let Some(theme_rect) = self.hit_map.theme_btn {
                    if contains(theme_rect) {
                        self.trigger_action(ActionId::ToggleTheme);
                        return;
                    }
                }

                for (rect, tab) in self.hit_map.tabs.clone() {
                    if contains(rect) {
                        self.finish_oem_edit();
                        self.active_tab = tab;
                        return;
                    }
                }

                if self.active_tab == ActiveTab::OemInfo {
                    for (rect, idx) in self.hit_map.oem_fields.clone() {
                        if contains(rect) {
                            if self.oem_selected != idx {
                                self.finish_oem_edit();
                                self.oem_selected = idx;
                                self.oem_editing = idx != 5;
                            } else {
                                self.toggle_current_item();
                            }
                            return;
                        }
                    }
                } else if let Some(list_rect) = self.hit_map.list_area {
                    if contains(list_rect) {
                        // Considera 1 linha de borda superior
                        if row > list_rect.y && row < list_rect.y + list_rect.height.saturating_sub(1)
                        {
                            let idx = self.hit_map.list_offset + (row - list_rect.y - 1) as usize;
                            match self.active_tab {
                                ActiveTab::Optimizations if idx < self.items.len() => {
                                    self.opt_selected = idx;
                                    self.opt_state.select(Some(idx));
                                    self.items[idx].checked = !self.items[idx].checked;
                                }
                                ActiveTab::Startup if idx < self.startup_items.len() => {
                                    self.startup_selected = idx;
                                    self.startup_state.select(Some(idx));
                                    self.startup_items[idx].enabled =
                                        !self.startup_items[idx].enabled;
                                }
                                ActiveTab::Programs if idx < self.programs.len() => {
                                    self.prog_selected = idx;
                                    self.prog_state.select(Some(idx));
                                    if self.install_rx.is_none()
                                        && self.winget_install_rx.is_none()
                                    {
                                        self.programs[idx].selected =
                                            !self.programs[idx].selected;
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn draw(&mut self, frame: &mut Frame) {
        self.hit_map = HitMap::default();
        let p = self.theme_mode.palette();
        let area = frame.area();

        frame.render_widget(Block::default().style(Style::default().bg(p.bg).fg(p.fg)), area);

        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3), // Header
                Constraint::Length(3), // Tabs
                Constraint::Min(10),   // Body
                Constraint::Length(3), // Action buttons
                Constraint::Length(2), // Status + hints
            ])
            .split(area);

        self.draw_header(frame, chunks[0], p);
        self.draw_tabs(frame, chunks[1], p);

        match self.active_tab {
            ActiveTab::Optimizations => self.draw_optimizations(frame, chunks[2], p),
            ActiveTab::Startup => self.draw_startup(frame, chunks[2], p),
            ActiveTab::OemInfo => self.draw_oem(frame, chunks[2], p),
            ActiveTab::Programs => self.draw_programs(frame, chunks[2], p),
        }

        self.draw_actions(frame, chunks[3], p);
        self.draw_footer(frame, chunks[4], p);

        if self.feedback_modal.is_some() {
            self.draw_modal(frame, area, p);
        }
    }

    fn draw_header(&mut self, frame: &mut Frame, area: Rect, p: ThemePalette) {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(p.border))
            .style(Style::default().bg(p.surface));
        let inner = block.inner(area);
        frame.render_widget(block, area);

        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Min(20), Constraint::Length(24), Constraint::Length(20)])
            .split(inner);

        let title = Paragraph::new(Line::from(vec![
            Span::styled(" IRYON SETUP ", Style::default().fg(p.accent).add_modifier(Modifier::BOLD)),
            Span::styled("• Otimizador Windows 10/11", Style::default().fg(p.fg_muted)),
        ]));
        frame.render_widget(title, cols[0]);

        let os_badge = Paragraph::new(Line::from(vec![
            Span::styled(
                format!(" {} ", self.os_version.display_name()),
                Style::default().fg(p.accent),
            ),
        ]))
        .alignment(Alignment::Right);
        frame.render_widget(os_badge, cols[1]);

        let theme_label = format!(" [T] Tema: {} ", self.theme_mode.label());
        let theme_btn = Paragraph::new(theme_label)
            .style(Style::default().fg(p.accent_fg).bg(p.accent).add_modifier(Modifier::BOLD))
            .alignment(Alignment::Center);
        frame.render_widget(theme_btn, cols[2]);
        self.hit_map.theme_btn = Some(cols[2]);
    }

    fn draw_tabs(&mut self, frame: &mut Frame, area: Rect, p: ThemePalette) {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(25),
                Constraint::Percentage(25),
                Constraint::Percentage(25),
                Constraint::Percentage(25),
            ])
            .split(area);

        for (i, tab) in ActiveTab::ALL.iter().enumerate() {
            let active = *tab == self.active_tab;
            let border_color = if active { p.accent } else { p.border };
            let text_style = if active {
                Style::default().fg(p.accent).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(p.fg_muted)
            };
            let w = Paragraph::new(tab.title())
                .style(text_style)
                .alignment(Alignment::Center)
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_type(BorderType::Rounded)
                        .border_style(Style::default().fg(border_color))
                        .style(Style::default().bg(if active { p.highlight_bg } else { p.surface })),
                );
            frame.render_widget(w, cols[i]);
            self.hit_map.tabs.push((cols[i], *tab));
        }
    }

    fn draw_optimizations(&mut self, frame: &mut Frame, area: Rect, p: ThemePalette) {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
            .split(area);

        let list_items: Vec<ListItem> = self
            .items
            .iter()
            .map(|item| {
                let mark = if item.checked { "[x]" } else { "[ ]" };
                let mark_color = if item.checked { p.ok } else { p.fg_muted };
                let scope = Self::scope_tag(item.scope);
                let pending = if item.checked != item.initial_state {
                    " *"
                } else {
                    ""
                };
                ListItem::new(Line::from(vec![
                    Span::styled(format!(" {mark} "), Style::default().fg(mark_color).add_modifier(Modifier::BOLD)),
                    Span::styled(format!("[{scope}] "), Style::default().fg(p.accent)),
                    Span::styled(item.title, Style::default().fg(p.fg)),
                    Span::styled(pending, Style::default().fg(p.warn).add_modifier(Modifier::BOLD)),
                ]))
            })
            .collect();

        let list = List::new(list_items)
            .block(
                Block::default()
                    .title(" Otimizações do Sistema (* = pendente) ")
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(Style::default().fg(p.border))
                    .style(Style::default().bg(p.surface)),
            )
            .highlight_style(Style::default().bg(p.highlight_bg).add_modifier(Modifier::BOLD));

        frame.render_stateful_widget(list, cols[0], &mut self.opt_state);
        self.hit_map.list_area = Some(cols[0]);
        self.hit_map.list_offset = self.opt_state.offset();

        let detail_lines = if let Some(item) = self.items.get(self.opt_selected) {
            let status_txt = if item.initial_state { "Aplicado no Windows" } else { "Padrão do Windows" };
            vec![
                Line::from(Span::styled(item.title, Style::default().fg(p.accent).add_modifier(Modifier::BOLD))),
                Line::from(""),
                Line::from(Span::styled(Self::friendly_description(item.id), Style::default().fg(p.fg))),
                Line::from(""),
                Line::from(Span::styled("Detalhe técnico:", Style::default().fg(p.fg_muted).add_modifier(Modifier::BOLD))),
                Line::from(Span::styled(item.description, Style::default().fg(p.fg_muted))),
                Line::from(""),
                Line::from(vec![
                    Span::styled("Estado atual: ", Style::default().fg(p.fg_muted)),
                    Span::styled(status_txt, Style::default().fg(if item.initial_state { p.ok } else { p.fg })),
                ]),
            ]
        } else {
            vec![Line::from("Nenhuma otimização disponível.")]
        };

        let details = Paragraph::new(detail_lines)
            .wrap(Wrap { trim: true })
            .block(
                Block::default()
                    .title(" Detalhes ")
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(Style::default().fg(p.border))
                    .style(Style::default().bg(p.surface)),
            );
        frame.render_widget(details, cols[1]);
    }

    fn draw_startup(&mut self, frame: &mut Frame, area: Rect, p: ThemePalette) {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
            .split(area);

        let list_items: Vec<ListItem> = self
            .startup_items
            .iter()
            .map(|item| {
                let (tag, col) = if item.enabled {
                    ("[ATIVO]     ", p.ok)
                } else {
                    ("[DESATIVADO]", p.err)
                };
                let pending = if item.enabled != item.initial_enabled {
                    " *"
                } else {
                    ""
                };
                ListItem::new(Line::from(vec![
                    Span::styled(format!(" {tag} "), Style::default().fg(col).add_modifier(Modifier::BOLD)),
                    Span::styled(item.name.as_str(), Style::default().fg(p.fg)),
                    Span::styled(pending, Style::default().fg(p.warn).add_modifier(Modifier::BOLD)),
                ]))
            })
            .collect();

        let list = List::new(list_items)
            .block(
                Block::default()
                    .title(" Aplicativos de Inicialização (StartupApproved) ")
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(Style::default().fg(p.border))
                    .style(Style::default().bg(p.surface)),
            )
            .highlight_style(Style::default().bg(p.highlight_bg).add_modifier(Modifier::BOLD));

        frame.render_stateful_widget(list, cols[0], &mut self.startup_state);
        self.hit_map.list_area = Some(cols[0]);
        self.hit_map.list_offset = self.startup_state.offset();

        let detail_lines = if let Some(item) = self.startup_items.get(self.startup_selected) {
            vec![
                Line::from(Span::styled(item.name.as_str(), Style::default().fg(p.accent).add_modifier(Modifier::BOLD))),
                Line::from(""),
                Line::from(vec![
                    Span::styled("Origem: ", Style::default().fg(p.fg_muted)),
                    Span::styled(item.scope.label(), Style::default().fg(p.fg)),
                ]),
                Line::from(""),
                Line::from(Span::styled("Comando:", Style::default().fg(p.fg_muted).add_modifier(Modifier::BOLD))),
                Line::from(Span::styled(item.command.as_str(), Style::default().fg(p.fg_muted))),
            ]
        } else {
            vec![Line::from("Nenhum aplicativo de inicialização encontrado.")]
        };

        let details = Paragraph::new(detail_lines)
            .wrap(Wrap { trim: true })
            .block(
                Block::default()
                    .title(" Detalhes ")
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(Style::default().fg(p.border))
                    .style(Style::default().bg(p.surface)),
            );
        frame.render_widget(details, cols[1]);
    }

    fn draw_oem(&mut self, frame: &mut Frame, area: Rect, p: ThemePalette) {
        let block = Block::default()
            .title(" Informações OEM (OEMInformation) ")
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(p.border))
            .style(Style::default().bg(p.surface));
        let inner = block.inner(area);
        frame.render_widget(block, area);

        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),
                Constraint::Length(3),
                Constraint::Length(3),
                Constraint::Length(3),
                Constraint::Length(3),
                Constraint::Length(3),
                Constraint::Min(1),
            ])
            .split(inner);

        let fields = [
            ("Fabricante (Manufacturer)", self.oem_info.manufacturer.as_str()),
            ("Modelo (Model)", self.oem_info.model.as_str()),
            ("Telefone de Suporte", self.oem_info.support_phone.as_str()),
            ("Horário de Suporte", self.oem_info.support_hours.as_str()),
            ("Site / URL de Suporte", self.oem_info.support_url.as_str()),
            ("Logo OEM (PNG/JPG/BMP — Enter abre seletor, E edita caminho)", self.oem_info.logo.as_str()),
        ];

        for (i, (label, val)) in fields.iter().enumerate() {
            let selected = self.oem_selected == i;
            let editing = selected && self.oem_editing;
            let border_color = if editing {
                p.ok
            } else if selected {
                p.accent
            } else {
                p.border
            };
            let title = if editing {
                format!(" {label} [EDITANDO — Enter/Esc conclui] ")
            } else {
                format!(" {label} ")
            };
            let display = if editing {
                format!("{val}|")
            } else {
                (*val).to_string()
            };
            let w = Paragraph::new(display)
                .style(Style::default().fg(p.fg))
                .block(
                    Block::default()
                        .title(title)
                        .borders(Borders::ALL)
                        .border_type(BorderType::Rounded)
                        .border_style(Style::default().fg(border_color))
                        .style(Style::default().bg(if selected { p.highlight_bg } else { p.bg })),
                );
            frame.render_widget(w, rows[i]);
            self.hit_map.oem_fields.push((rows[i], i));
        }

        let logo_exists = !self.oem_info.logo.trim().is_empty() && Path::new(self.oem_info.logo.trim()).exists();
        let hint = Paragraph::new(Line::from(vec![
            Span::styled("Status da logo: ", Style::default().fg(p.fg_muted)),
            if logo_exists {
                Span::styled("Arquivo encontrado (será convertido para BMP 120×120 ao salvar)", Style::default().fg(p.ok))
            } else {
                Span::styled("Arquivo não encontrado ou vazio", Style::default().fg(p.warn))
            },
        ]));
        frame.render_widget(hint, rows[6]);
    }

    fn draw_programs(&mut self, frame: &mut Frame, area: Rect, p: ThemePalette) {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
            .split(area);

        let list_items: Vec<ListItem> = self
            .programs
            .iter()
            .map(|pr| {
                let mark = if pr.selected { "[x]" } else { "[ ]" };
                let mark_color = if pr.selected { p.ok } else { p.fg_muted };
                let cat = match pr.entry.category {
                    ProgramCategory::Browsers => "Nav",
                    ProgramCategory::UtilitiesAndProductivity => "Util",
                };
                let (st_txt, st_col) = match &pr.state {
                    ProgramInstallState::Idle => ("", p.fg_muted),
                    ProgramInstallState::Installing => (" [Instalando...]", p.warn),
                    ProgramInstallState::Installed => (" [Instalado]", p.ok),
                    ProgramInstallState::Failed(_) => (" [Erro]", p.err),
                };
                ListItem::new(Line::from(vec![
                    Span::styled(format!(" {mark} "), Style::default().fg(mark_color).add_modifier(Modifier::BOLD)),
                    Span::styled(format!("[{cat}] "), Style::default().fg(p.accent)),
                    Span::styled(pr.entry.name, Style::default().fg(p.fg)),
                    Span::styled(st_txt, Style::default().fg(st_col).add_modifier(Modifier::BOLD)),
                ]))
            })
            .collect();

        let title = if self.winget_available {
            " Programas Essenciais (winget pronto) "
        } else {
            " Programas Essenciais (winget NÃO detectado — [W] Instalar) "
        };

        let list = List::new(list_items)
            .block(
                Block::default()
                    .title(title)
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(Style::default().fg(p.border))
                    .style(Style::default().bg(p.surface)),
            )
            .highlight_style(Style::default().bg(p.highlight_bg).add_modifier(Modifier::BOLD));

        frame.render_stateful_widget(list, cols[0], &mut self.prog_state);
        self.hit_map.list_area = Some(cols[0]);
        self.hit_map.list_offset = self.prog_state.offset();

        let detail_lines = if let Some(pr) = self.programs.get(self.prog_selected) {
            let mut lines = vec![
                Line::from(Span::styled(pr.entry.name, Style::default().fg(p.accent).add_modifier(Modifier::BOLD))),
                Line::from(""),
                Line::from(Span::styled(pr.entry.description, Style::default().fg(p.fg))),
                Line::from(""),
                Line::from(vec![
                    Span::styled("ID winget: ", Style::default().fg(p.fg_muted)),
                    Span::styled(pr.entry.winget_id, Style::default().fg(p.fg_muted)),
                ]),
            ];
            if let ProgramInstallState::Failed(err) = &pr.state {
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled("Erro:", Style::default().fg(p.err).add_modifier(Modifier::BOLD))));
                lines.push(Line::from(Span::styled(err.as_str(), Style::default().fg(p.err))));
            }
            lines
        } else {
            vec![Line::from("Nenhum programa na lista.")]
        };

        let details = Paragraph::new(detail_lines)
            .wrap(Wrap { trim: true })
            .block(
                Block::default()
                    .title(" Detalhes do Programa ")
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(Style::default().fg(p.border))
                    .style(Style::default().bg(p.surface)),
            );
        frame.render_widget(details, cols[1]);
    }

    fn draw_actions(&mut self, frame: &mut Frame, area: Rect, p: ThemePalette) {
        let btns: Vec<(String, ActionId, bool)> = match self.active_tab {
            ActiveTab::Optimizations => {
                let pending = self.pending_changes_count();
                let apply_lbl = if pending > 0 {
                    format!("[A/Enter] Aplicar ({pending})")
                } else {
                    "[A/Enter] Aplicar".to_string()
                };
                let mut v = vec![
                    ("[L] Perfil Leve".to_string(), ActionId::OptLightProfile, false),
                    ("[D] Desmarcar Tudo".to_string(), ActionId::OptUncheckAll, false),
                    ("[R] Recarregar".to_string(), ActionId::OptReload, false),
                    (apply_lbl, ActionId::OptApply, true),
                ];
                if self.needs_explorer_restart {
                    v.push(("[E] Reiniciar Explorer".to_string(), ActionId::RestartExplorer, false));
                }
                v
            }
            ActiveTab::Startup => {
                let pending = self.startup_items.iter().filter(|s| s.enabled != s.initial_enabled).count();
                let apply_lbl = if pending > 0 {
                    format!("[A/Enter] Salvar ({pending})")
                } else {
                    "[A/Enter] Salvar".to_string()
                };
                vec![
                    ("[R] Recarregar".to_string(), ActionId::StartupReload, false),
                    (apply_lbl, ActionId::StartupApply, true),
                ]
            }
            ActiveTab::OemInfo => vec![
                ("[L] Escolher Logo".to_string(), ActionId::OemBrowseLogo, false),
                ("[P] Padrão Iryon".to_string(), ActionId::OemDefaults, false),
                ("[X] Limpar OEM".to_string(), ActionId::OemClear, false),
                ("[R] Recarregar".to_string(), ActionId::OemReload, false),
                ("[S] Salvar OEM".to_string(), ActionId::OemSave, true),
            ],
            ActiveTab::Programs => {
                let selected = self.programs.iter().filter(|pr| pr.selected).count();
                let mut v = vec![
                    ("[A] Selecionar Todos".to_string(), ActionId::ProgSelectAll, false),
                    ("[D] Limpar Seleção".to_string(), ActionId::ProgClearAll, false),
                    (format!("[I/Enter] Instalar ({selected})"), ActionId::ProgInstall, true),
                ];
                if !self.winget_available {
                    v.push(("[W] Instalar Winget".to_string(), ActionId::ProgInstallWinget, false));
                }
                v
            }
        };

        let constraints: Vec<Constraint> = btns
            .iter()
            .map(|_| Constraint::Ratio(1, btns.len() as u32))
            .collect();
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints(constraints)
            .split(area);

        for (i, (label, action, primary)) in btns.into_iter().enumerate() {
            let style = if primary {
                Style::default().fg(p.accent_fg).bg(p.accent).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(p.fg).bg(p.surface)
            };
            let w = Paragraph::new(label)
                .style(style)
                .alignment(Alignment::Center)
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_type(BorderType::Rounded)
                        .border_style(Style::default().fg(if primary { p.accent } else { p.border })),
                );
            frame.render_widget(w, cols[i]);
            self.hit_map.buttons.push((cols[i], action));
        }
    }

    fn draw_footer(&self, frame: &mut Frame, area: Rect, p: ThemePalette) {
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(1), Constraint::Length(1)])
            .split(area);

        let (dot_col, status_txt) = if let Some(msg) = &self.status_message {
            (if self.status_is_error { p.err } else { p.ok }, msg.clone())
        } else {
            (p.ok, "Pronto. Use o mouse ou teclado para navegar.".to_string())
        };

        let status = Paragraph::new(Line::from(vec![
            Span::styled(" ● ", Style::default().fg(dot_col)),
            Span::styled(status_txt, Style::default().fg(p.fg_muted)),
        ]));
        frame.render_widget(status, rows[0]);

        let hints = Paragraph::new(
            " Atalhos: [1-4/←→] Abas | [↑↓/Scroll] Navegar | [Espaço/Clique] Marcar | [T] Tema | [Q/Esc] Sair",
        )
        .style(Style::default().fg(p.fg_muted));
        frame.render_widget(hints, rows[1]);
    }

    fn draw_modal(&mut self, frame: &mut Frame, area: Rect, p: ThemePalette) {
        let Some(modal) = self.feedback_modal.clone() else {
            return;
        };

        let width = area.width.saturating_sub(10).min(68).max(36);
        let height = area.height.saturating_sub(6).min(16).max(10);
        let popup = Rect::new(
            area.x + (area.width.saturating_sub(width)) / 2,
            area.y + (area.height.saturating_sub(height)) / 2,
            width,
            height,
        );

        frame.render_widget(Clear, popup);

        let border_col = if modal.is_error { p.err } else { p.accent };
        let block = Block::default()
            .title(format!(" {} ", modal.title))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(border_col))
            .style(Style::default().bg(p.surface).fg(p.fg));
        let inner = block.inner(popup);
        frame.render_widget(block, popup);

        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(4), Constraint::Length(3)])
            .split(inner);

        let mut lines = vec![Line::from(Span::styled(modal.message, Style::default().fg(p.fg)))];
        if let Some(sol) = modal.solution {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "Possível solução:",
                Style::default().fg(p.accent).add_modifier(Modifier::BOLD),
            )));
            lines.push(Line::from(Span::styled(sol, Style::default().fg(p.fg_muted))));
        }

        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), chunks[0]);

        let has_extra = modal.offer_restart_explorer || modal.offer_install_winget;
        if has_extra {
            let btn_cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
                .split(chunks[1]);

            let extra_lbl = if modal.offer_restart_explorer {
                "[E] Reiniciar Explorer"
            } else {
                "[W] Instalar Winget"
            };
            let extra_btn = Paragraph::new(extra_lbl)
                .alignment(Alignment::Center)
                .style(Style::default().fg(p.fg).bg(p.bg))
                .block(Block::default().borders(Borders::ALL).border_type(BorderType::Rounded));
            frame.render_widget(extra_btn, btn_cols[0]);
            self.hit_map.buttons.push((btn_cols[0], ActionId::ModalAction));

            let ok_btn = Paragraph::new("[Enter/Esc] OK")
                .alignment(Alignment::Center)
                .style(Style::default().fg(p.accent_fg).bg(p.accent).add_modifier(Modifier::BOLD))
                .block(Block::default().borders(Borders::ALL).border_type(BorderType::Rounded).border_style(Style::default().fg(p.accent)));
            frame.render_widget(ok_btn, btn_cols[1]);
            self.hit_map.buttons.push((btn_cols[1], ActionId::ModalClose));
        } else {
            let ok_btn = Paragraph::new("[Enter/Esc] OK")
                .alignment(Alignment::Center)
                .style(Style::default().fg(p.accent_fg).bg(p.accent).add_modifier(Modifier::BOLD))
                .block(Block::default().borders(Borders::ALL).border_type(BorderType::Rounded).border_style(Style::default().fg(p.accent)));
            frame.render_widget(ok_btn, chunks[1]);
            self.hit_map.buttons.push((chunks[1], ActionId::ModalClose));
        }
    }
}

/// Inicia a interface TUI no terminal nativo do Windows.
pub fn run(os_version: WindowsVersion) -> io::Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(
        stdout,
        EnterAlternateScreen,
        EnableMouseCapture,
        SetTitle("Iryon Setup - Otimizador Windows 10/11")
    )?;
    let _guard = TerminalGuard;

    let backend = CrosstermBackend::new(stdout);
    let mut terminal: Terminal<CrosstermBackend<Stdout>> = Terminal::new(backend)?;
    let mut app = TuiApp::new(os_version);

    while !app.should_quit {
        app.poll_install_events();
        terminal.draw(|frame| app.draw(frame))?;

        if event::poll(Duration::from_millis(100))? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => app.handle_key(key.code),
                Event::Mouse(mouse) => app.handle_mouse(mouse.kind, mouse.column, mouse.row),
                _ => {}
            }
        }
    }

    Ok(())
}
