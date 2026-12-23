//! Interface de terminal interativa (TUI) do **Iryon Setup** usando `ratatui` + `crossterm`.
//!
//! Funciona 100% no console nativo do Windows sem dependência de GPU, DirectX,
//! Vulkan ou OpenGL, mantendo suporte completo a teclado, mouse e temas Claro/Escuro.

use std::io::{self, Stdout};
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::thread;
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
    Block, BorderType, Borders, Clear, Gauge, List, ListItem, ListState, Paragraph, Wrap,
};
use ratatui::{Frame, Terminal};

use crate::oem::{convert_and_install_logo, format_br_phone, pick_logo_image_file, OemInfo};
use crate::optimizations::{
    load_optimizations_for_os, start_apply_pending_changes, OptProgressEvent, OptimizationId,
    OptimizationItem, OptimizationScope,
};
use crate::os::WindowsVersion;
use crate::programs::{
    find_local_installer, is_winget_available, load_essential_programs,
    load_local_installers_dir, pick_installers_folder, refresh_programs_with_local,
    save_local_installers_dir, start_batch_install, start_winget_install, InstallProgressEvent,
    ProgramInstallState, ProgramItem, ProgramOrigin,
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
    ProgBrowseFolder,
    ProgEditFolder,
    ProgInstall,
    ProgInstallWinget,
    ModalClose,
    ModalAction,
}

#[derive(Debug, Clone)]
struct ActivityProgress {
    label: String,
    current: usize,
    total: usize, // 0 = barra indeterminada animada
}

enum SimpleTaskOutcome {
    StartupApplied {
        items: Vec<StartupItem>,
        result: Result<usize, String>,
    },
    OemSaved {
        updated_logo: String,
        result: Result<(), String>,
        logo_err: Option<String>,
    },
    ExplorerRestarted,
}

#[derive(Default)]
struct HitMap {
    theme_btn: Option<Rect>,
    tabs: Vec<(Rect, ActiveTab)>,
    list_area: Option<Rect>,
    list_offset: usize,
    oem_fields: Vec<(Rect, usize)>,
    prog_dir_box: Option<Rect>,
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
    local_installers_dir: String,
    prog_editing_dir: bool,
    install_rx: Option<Receiver<InstallProgressEvent>>,
    winget_available: bool,
    winget_install_rx: Option<Receiver<Result<(), String>>>,
    opt_rx: Option<Receiver<OptProgressEvent>>,
    simple_task_rx: Option<Receiver<SimpleTaskOutcome>>,
    activity_progress: Option<ActivityProgress>,
    spinner_tick: usize,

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
        let local_installers_path = load_local_installers_dir();
        let programs = load_essential_programs(&local_installers_path);
        let theme_mode = ThemeMode::load();
        let winget_available = is_winget_available();
        let local_installers_dir = local_installers_path.to_string_lossy().to_string();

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
            local_installers_dir,
            prog_editing_dir: false,
            install_rx: None,
            winget_available,
            winget_install_rx: None,
            opt_rx: None,
            simple_task_rx: None,
            activity_progress: None,
            spinner_tick: 0,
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
            OptimizationId::HideTaskbarSearch => {
                "Oculta a caixa ou ícone de pesquisa na barra de tarefas do Windows."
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

    fn is_busy(&self) -> bool {
        self.install_rx.is_some()
            || self.winget_install_rx.is_some()
            || self.opt_rx.is_some()
            || self.simple_task_rx.is_some()
    }

    fn poll_background_tasks(&mut self) {
        if self.activity_progress.is_some() {
            self.spinner_tick = self.spinner_tick.wrapping_add(1);
        }

        // 1. Instalação de programas em lote
        let mut completed: Option<(usize, usize)> = None;
        if let Some(rx) = &self.install_rx {
            while let Ok(event) = rx.try_recv() {
                match event {
                    InstallProgressEvent::Started {
                        item_id,
                        name,
                        index,
                        total,
                    } => {
                        if let Some(p) = self.programs.iter_mut().find(|p| p.id() == item_id) {
                            p.state = ProgramInstallState::Installing;
                        }
                        self.activity_progress = Some(ActivityProgress {
                            label: format!("Instalando {name}"),
                            current: index,
                            total,
                        });
                        self.status_is_error = false;
                        self.status_message =
                            Some(format!("Instalando ({index}/{total}): {name}..."));
                    }
                    InstallProgressEvent::FallbackLocal {
                        name,
                        file_name,
                    } => {
                        self.status_is_error = false;
                        self.status_message = Some(format!(
                            "Winget falhou para {name}; tentando instalador local ({file_name})..."
                        ));
                    }
                    InstallProgressEvent::FinishedItem { item_id, result } => {
                        if let Some(p) = self.programs.iter_mut().find(|p| p.id() == item_id) {
                            p.state = match result {
                                Ok(crate::programs::InstallSource::Winget) => {
                                    p.selected = false;
                                    ProgramInstallState::Installed
                                }
                                Ok(crate::programs::InstallSource::Local(file_name)) => {
                                    p.selected = false;
                                    ProgramInstallState::InstalledLocal(file_name)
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
            self.activity_progress = None;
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

        // 2. Instalação do Winget
        let mut winget_done = None;
        if let Some(rx) = &self.winget_install_rx {
            if let Ok(res) = rx.try_recv() {
                winget_done = Some(res);
            }
        }
        if let Some(res) = winget_done {
            self.winget_install_rx = None;
            self.activity_progress = None;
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

        // 3. Aplicação de otimizações do sistema
        let mut opt_done = None;
        if let Some(rx) = &self.opt_rx {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    OptProgressEvent::Started {
                        title,
                        index,
                        total,
                    } => {
                        self.activity_progress = Some(ActivityProgress {
                            label: format!("Aplicando: {title}"),
                            current: index,
                            total,
                        });
                        self.status_is_error = false;
                        self.status_message =
                            Some(format!("Aplicando otimização ({index}/{total}): {title}..."));
                    }
                    OptProgressEvent::ItemSucceeded { id, new_state } => {
                        if let Some(item) = self.items.iter_mut().find(|i| i.id == id) {
                            item.initial_state = new_state;
                            item.checked = new_state;
                        }
                    }
                    OptProgressEvent::Completed(summary) => {
                        opt_done = Some(summary);
                    }
                }
            }
        }
        if let Some(summary) = opt_done {
            self.opt_rx = None;
            self.activity_progress = None;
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

        // 4. Tarefas rápidas em segundo plano (Inicialização, OEM, Explorer)
        let mut simple_done = None;
        if let Some(rx) = &self.simple_task_rx {
            if let Ok(outcome) = rx.try_recv() {
                simple_done = Some(outcome);
            }
        }
        if let Some(outcome) = simple_done {
            self.simple_task_rx = None;
            self.activity_progress = None;
            match outcome {
                SimpleTaskOutcome::StartupApplied { items, result } => {
                    self.startup_items = items;
                    match result {
                        Ok(0) => self.show_success_modal(
                            "Nenhuma alteração pendente",
                            "Todos os aplicativos já estão no estado configurado.",
                            None,
                            false,
                        ),
                        Ok(count) => self.show_success_modal(
                            "Inicialização atualizada",
                            format!("{count} aplicativo(s) atualizado(s) na inicialização do Windows."),
                            None,
                            false,
                        ),
                        Err(err) => {
                            let sol = Self::suggest_solution(&err);
                            self.show_error_modal("Erro ao atualizar inicialização", err, Some(sol), false);
                        }
                    }
                }
                SimpleTaskOutcome::OemSaved {
                    updated_logo,
                    result,
                    logo_err,
                } => {
                    self.oem_info.logo = updated_logo;
                    if let Some(err) = logo_err {
                        let sol = Self::suggest_solution(&err);
                        self.show_error_modal("Erro ao converter logo", err, Some(sol), false);
                    } else {
                        match result {
                            Ok(()) => self.show_success_modal(
                                "Informações OEM salvas",
                                "As informações OEM foram gravadas no Registro do Windows com sucesso.",
                                None,
                                false,
                            ),
                            Err(err) => {
                                let sol = Self::suggest_solution(&err);
                                self.show_error_modal("Erro ao salvar OEM", err, Some(sol), false);
                            }
                        }
                    }
                }
                SimpleTaskOutcome::ExplorerRestarted => {
                    self.needs_explorer_restart = false;
                    self.show_success_modal(
                        "Explorer reiniciado",
                        "O Windows Explorer foi reiniciado com sucesso.",
                        None,
                        false,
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
                if self.is_busy() {
                    return;
                }
                let pending_count = self.pending_changes_count();
                if pending_count == 0 {
                    self.show_success_modal(
                        "Nenhuma alteração pendente",
                        "Todas as opções selecionadas já correspondem ao estado atual do Windows.",
                        None,
                        false,
                    );
                    return;
                }
                self.activity_progress = Some(ActivityProgress {
                    label: "Iniciando otimizações".to_string(),
                    current: 0,
                    total: pending_count,
                });
                self.opt_rx = Some(start_apply_pending_changes(self.items.clone()));
            }
            ActionId::RestartExplorer => {
                if self.is_busy() {
                    return;
                }
                let (tx, rx) = mpsc::channel();
                self.activity_progress = Some(ActivityProgress {
                    label: "Reiniciando Windows Explorer...".to_string(),
                    current: 0,
                    total: 0,
                });
                self.simple_task_rx = Some(rx);
                thread::spawn(move || {
                    let _ = run_powershell("Stop-Process -Name explorer -Force; Start-Process explorer.exe");
                    let _ = tx.send(SimpleTaskOutcome::ExplorerRestarted);
                });
            }
            ActionId::StartupReload => {
                if self.is_busy() {
                    return;
                }
                self.startup_items = load_startup_items();
                self.startup_selected = self.startup_selected.min(self.startup_items.len().saturating_sub(1));
                self.startup_state.select((!self.startup_items.is_empty()).then_some(self.startup_selected));
                self.status_is_error = false;
                self.status_message = Some("Lista de inicialização recarregada.".to_string());
            }
            ActionId::StartupApply => {
                if self.is_busy() {
                    return;
                }
                let mut items_clone = self.startup_items.clone();
                let (tx, rx) = mpsc::channel();
                self.activity_progress = Some(ActivityProgress {
                    label: "Aplicando alterações de inicialização...".to_string(),
                    current: 0,
                    total: 0,
                });
                self.simple_task_rx = Some(rx);
                thread::spawn(move || {
                    let result = apply_startup_changes(&mut items_clone);
                    let _ = tx.send(SimpleTaskOutcome::StartupApplied {
                        items: items_clone,
                        result,
                    });
                });
            }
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
                if self.is_busy() {
                    return;
                }
                self.finish_oem_edit();
                self.oem_info.support_phone = format_br_phone(&self.oem_info.support_phone);
                let mut oem_clone = self.oem_info.clone();
                let (tx, rx) = mpsc::channel();
                self.activity_progress = Some(ActivityProgress {
                    label: "Convertendo logo e salvando informações OEM...".to_string(),
                    current: 0,
                    total: 0,
                });
                self.simple_task_rx = Some(rx);
                thread::spawn(move || {
                    let trimmed_logo = oem_clone.logo.trim().to_string();
                    let lower = trimmed_logo.to_lowercase();
                    let mut logo_err: Option<String> = None;
                    if lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
                        match convert_and_install_logo(Path::new(&trimmed_logo)) {
                            Ok(dest_path) => oem_clone.logo = dest_path,
                            Err(err) => logo_err = Some(err),
                        }
                    }
                    let result = if logo_err.is_none() {
                        oem_clone.save_to_registry()
                    } else {
                        Ok(())
                    };
                    let _ = tx.send(SimpleTaskOutcome::OemSaved {
                        updated_logo: oem_clone.logo,
                        result,
                        logo_err,
                    });
                });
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
            ActionId::ProgBrowseFolder => {
                if self.install_rx.is_none() && self.winget_install_rx.is_none() {
                    self.prog_editing_dir = false;
                    if let Some(folder) = pick_installers_folder() {
                        self.local_installers_dir = folder.to_string_lossy().to_string();
                        self.refresh_programs_list();
                        match save_local_installers_dir(&folder) {
                            Ok(()) => {
                                self.status_is_error = false;
                                self.status_message = Some(format!(
                                    "Pasta de instaladores definida: {}",
                                    self.local_installers_dir
                                ));
                            }
                            Err(err) => {
                                self.status_is_error = true;
                                self.status_message = Some(format!(
                                    "Pasta selecionada, mas falhou ao salvar config: {err}"
                                ));
                            }
                        }
                    }
                }
            }
            ActionId::ProgEditFolder => {
                if self.install_rx.is_none() && self.winget_install_rx.is_none() {
                    self.prog_editing_dir = !self.prog_editing_dir;
                    if !self.prog_editing_dir {
                        self.commit_local_installers_dir();
                    }
                }
            }
            ActionId::ProgInstall => {
                if self.install_rx.is_some() || self.winget_install_rx.is_some() {
                    return;
                }
                if self.prog_editing_dir {
                    self.prog_editing_dir = false;
                    self.commit_local_installers_dir();
                }
                let selected_origins: Vec<ProgramOrigin> = self
                    .programs
                    .iter()
                    .filter(|pr| pr.selected)
                    .map(|pr| pr.origin.clone())
                    .collect();
                if selected_origins.is_empty() {
                    return;
                }
                self.winget_available = is_winget_available();
                let local_dir_trimmed = self.local_installers_dir.trim();
                let local_dir = if local_dir_trimmed.is_empty() {
                    None
                } else {
                    Some(std::path::PathBuf::from(local_dir_trimmed))
                };
                let has_local_match = selected_origins.iter().any(|origin| match origin {
                    ProgramOrigin::LocalFile { .. } => true,
                    ProgramOrigin::Catalog(entry) => local_dir
                        .as_deref()
                        .and_then(|dir| find_local_installer(dir, entry))
                        .is_some(),
                });

                if !self.winget_available && !has_local_match {
                    self.show_error_modal(
                        "Winget não encontrado",
                        "O winget.exe não está disponível e nenhum instalador compatível foi encontrado na pasta local.",
                        Some("Pressione Instalar Winget ou selecione/adicione os executáveis (.exe/.msi) na pasta de instaladores locais.".to_string()),
                        true,
                    );
                } else {
                    let total = selected_origins.len();
                    self.activity_progress = Some(ActivityProgress {
                        label: "Preparando instalação de programas".to_string(),
                        current: 0,
                        total,
                    });
                    self.install_rx = Some(start_batch_install(
                        selected_origins,
                        local_dir,
                        self.winget_available,
                    ));
                }
            }
            ActionId::ProgInstallWinget => {
                if !self.is_busy() {
                    self.feedback_modal = None;
                    self.status_is_error = false;
                    self.status_message =
                        Some("Baixando e instalando o Winget (App Installer) + dependências...".to_string());
                    self.activity_progress = Some(ActivityProgress {
                        label: "Baixando e instalando Winget + dependências...".to_string(),
                        current: 0,
                        total: 0,
                    });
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

        // Modo de edição do caminho da pasta de instaladores locais na aba Programas
        if self.active_tab == ActiveTab::Programs && self.prog_editing_dir {
            match code {
                KeyCode::Esc => {
                    self.prog_editing_dir = false;
                    self.local_installers_dir =
                        load_local_installers_dir().to_string_lossy().to_string();
                }
                KeyCode::Enter => {
                    self.prog_editing_dir = false;
                    self.commit_local_installers_dir();
                }
                KeyCode::Backspace => {
                    self.local_installers_dir.pop();
                }
                KeyCode::Char(c) => {
                    self.local_installers_dir.push(c);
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
                ActiveTab::Programs => {
                    self.refresh_programs_list();
                    self.status_is_error = false;
                    self.status_message = Some("Lista de instaladores locais atualizada.".to_string());
                }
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
                } else if self.active_tab == ActiveTab::Programs {
                    self.trigger_action(ActionId::ProgEditFolder);
                }
            }
            KeyCode::Char('s') | KeyCode::Char('S') if self.active_tab == ActiveTab::OemInfo => {
                self.trigger_action(ActionId::OemSave);
            }
            KeyCode::Char('p') | KeyCode::Char('P') => match self.active_tab {
                ActiveTab::OemInfo => self.trigger_action(ActionId::OemDefaults),
                ActiveTab::Programs => self.trigger_action(ActionId::ProgBrowseFolder),
                _ => {}
            },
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
                } else if self.active_tab == ActiveTab::Programs
                    && self.hit_map.prog_dir_box.is_some_and(contains)
                {
                    if self.install_rx.is_none() && self.winget_install_rx.is_none() {
                        self.prog_editing_dir = true;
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

        let has_progress = self.activity_progress.is_some();
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints(if has_progress {
                vec![
                    Constraint::Length(3), // Header
                    Constraint::Length(3), // Tabs
                    Constraint::Min(8),    // Body
                    Constraint::Length(3), // Progress bar
                    Constraint::Length(3), // Action buttons
                    Constraint::Length(2), // Status + hints
                ]
            } else {
                vec![
                    Constraint::Length(3), // Header
                    Constraint::Length(3), // Tabs
                    Constraint::Min(10),   // Body
                    Constraint::Length(3), // Action buttons
                    Constraint::Length(2), // Status + hints
                ]
            })
            .split(area);

        self.draw_header(frame, chunks[0], p);
        self.draw_tabs(frame, chunks[1], p);

        match self.active_tab {
            ActiveTab::Optimizations => self.draw_optimizations(frame, chunks[2], p),
            ActiveTab::Startup => self.draw_startup(frame, chunks[2], p),
            ActiveTab::OemInfo => self.draw_oem(frame, chunks[2], p),
            ActiveTab::Programs => self.draw_programs(frame, chunks[2], p),
        }

        if has_progress {
            self.draw_progress_bar(frame, chunks[3], p);
            self.draw_actions(frame, chunks[4], p);
            self.draw_footer(frame, chunks[5], p);
        } else {
            self.draw_actions(frame, chunks[3], p);
            self.draw_footer(frame, chunks[4], p);
        }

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
                Constraint::Min(2),
            ])
            .split(inner);

        let fields = [
            ("Fabricante (Manufacturer)", self.oem_info.manufacturer.as_str()),
            ("Modelo (Model)", self.oem_info.model.as_str()),
            ("Telefone de Suporte", self.oem_info.support_phone.as_str()),
            ("Horário de Suporte", self.oem_info.support_hours.as_str()),
            ("Site / URL de Suporte", self.oem_info.support_url.as_str()),
            ("Logo OEM (Enter=seletor, E=editar)", self.oem_info.logo.as_str()),
        ];

        for row_idx in 0..3 {
            let cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
                .split(rows[row_idx]);

            for col_idx in 0..2 {
                let i = row_idx * 2 + col_idx;
                let (label, val) = fields[i];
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
                    format!(" {label} [EDITANDO — Enter/Esc] ")
                } else {
                    format!(" {label} ")
                };
                let display = if editing {
                    format!("{val}|")
                } else {
                    val.to_string()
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
                frame.render_widget(w, cols[col_idx]);
                self.hit_map.oem_fields.push((cols[col_idx], i));
            }
        }

        let logo_exists = !self.oem_info.logo.trim().is_empty() && Path::new(self.oem_info.logo.trim()).exists();
        let hint = Paragraph::new(vec![
            Line::from(vec![
                Span::styled("Status da logo: ", Style::default().fg(p.fg_muted)),
                if logo_exists {
                    Span::styled("Arquivo encontrado (será convertido para BMP 120×120 ao salvar)", Style::default().fg(p.ok))
                } else {
                    Span::styled("Arquivo não encontrado ou vazio", Style::default().fg(p.warn))
                },
            ]),
            Line::from(Span::styled(
                "Dica: clique em um campo ou use ↑↓/Enter para editar, Tab para avançar e [S] para salvar.",
                Style::default().fg(p.fg_muted),
            )),
        ]);
        frame.render_widget(hint, rows[3]);
    }

    fn refresh_programs_list(&mut self) {
        let path = std::path::PathBuf::from(self.local_installers_dir.trim());
        refresh_programs_with_local(&mut self.programs, &path);
        if self.programs.is_empty() {
            self.prog_selected = 0;
            self.prog_state.select(None);
        } else {
            self.prog_selected = self.prog_selected.min(self.programs.len() - 1);
            self.prog_state.select(Some(self.prog_selected));
        }
    }

    fn commit_local_installers_dir(&mut self) {
        let trimmed = self.local_installers_dir.trim().to_string();
        if trimmed.is_empty() {
            let def = crate::programs::default_local_installers_dir();
            self.local_installers_dir = def.to_string_lossy().to_string();
        } else {
            self.local_installers_dir = trimmed;
        }

        self.refresh_programs_list();

        let path = std::path::PathBuf::from(&self.local_installers_dir);
        match save_local_installers_dir(&path) {
            Ok(()) => {
                self.status_is_error = false;
                self.status_message = Some(format!(
                    "Pasta de instaladores salva: {}",
                    self.local_installers_dir
                ));
            }
            Err(err) => {
                self.status_is_error = true;
                self.status_message = Some(err);
            }
        }
    }

    fn draw_programs(&mut self, frame: &mut Frame, area: Rect, p: ThemePalette) {
        let outer = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(3), Constraint::Min(6)])
            .split(area);

        let local_path = std::path::Path::new(self.local_installers_dir.trim());
        let detected_count = self
            .programs
            .iter()
            .filter(|pr| match &pr.origin {
                ProgramOrigin::LocalFile { .. } => true,
                ProgramOrigin::Catalog(entry) => find_local_installer(local_path, entry).is_some(),
            })
            .count();

        let dir_title = if self.prog_editing_dir {
            " Pasta de Instaladores Locais (editando — Enter salva, Esc cancela) "
        } else {
            " Pasta de Instaladores Locais / Fallback ([P] Procurar | [E] Editar) "
        };
        let dir_border = if self.prog_editing_dir { p.accent } else { p.border };
        let dir_text = if self.prog_editing_dir {
            Line::from(vec![
                Span::styled(&self.local_installers_dir, Style::default().fg(p.fg).add_modifier(Modifier::BOLD)),
                Span::styled("|", Style::default().fg(p.accent).add_modifier(Modifier::BOLD)),
            ])
        } else {
            let (badge_txt, badge_col) = if detected_count > 0 {
                (format!("  • {detected_count} instalador(es) detectado(s)"), p.ok)
            } else if local_path.is_dir() {
                ("  • pasta vazia / nenhum instalador compatível".to_string(), p.fg_muted)
            } else {
                ("  • pasta ainda não existe".to_string(), p.fg_muted)
            };
            Line::from(vec![
                Span::styled(" ", Style::default()),
                Span::styled(&self.local_installers_dir, Style::default().fg(p.fg)),
                Span::styled(badge_txt, Style::default().fg(badge_col)),
            ])
        };

        let dir_box = Paragraph::new(dir_text).block(
            Block::default()
                .title(dir_title)
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(dir_border))
                .style(Style::default().bg(p.surface)),
        );
        frame.render_widget(dir_box, outer[0]);
        self.hit_map.prog_dir_box = Some(outer[0]);

        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
            .split(outer[1]);

        let list_items: Vec<ListItem> = self
            .programs
            .iter()
            .map(|pr| {
                let mark = if pr.selected { "[x]" } else { "[ ]" };
                let mark_color = if pr.selected { p.ok } else { p.fg_muted };
                let cat = pr.category_tag();
                let has_local = match &pr.origin {
                    ProgramOrigin::LocalFile { .. } => false,
                    ProgramOrigin::Catalog(entry) => find_local_installer(local_path, entry).is_some(),
                };
                let (st_txt, st_col) = match &pr.state {
                    ProgramInstallState::Idle => ("", p.fg_muted),
                    ProgramInstallState::Installing => (" [Instalando...]", p.warn),
                    ProgramInstallState::Installed => (" [Instalado]", p.ok),
                    ProgramInstallState::InstalledLocal(_) => (" [Instalado (Local)]", p.ok),
                    ProgramInstallState::Failed(_) => (" [Erro]", p.err),
                };
                let mut spans = vec![
                    Span::styled(format!(" {mark} "), Style::default().fg(mark_color).add_modifier(Modifier::BOLD)),
                    Span::styled(format!("[{cat}] "), Style::default().fg(p.accent)),
                    Span::styled(pr.name().to_string(), Style::default().fg(p.fg)),
                ];
                if has_local && pr.state == ProgramInstallState::Idle {
                    spans.push(Span::styled(" [Local disponível]", Style::default().fg(p.ok)));
                }
                if !st_txt.is_empty() {
                    spans.push(Span::styled(st_txt, Style::default().fg(st_col).add_modifier(Modifier::BOLD)));
                }
                ListItem::new(Line::from(spans))
            })
            .collect();

        let title = if self.winget_available {
            " Programas Essenciais (winget pronto + fallback local) "
        } else {
            " Programas Essenciais (winget NÃO detectado — [W] Instalar ou usar pasta local) "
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
                Line::from(Span::styled(pr.name().to_string(), Style::default().fg(p.accent).add_modifier(Modifier::BOLD))),
                Line::from(""),
                Line::from(Span::styled(pr.description().to_string(), Style::default().fg(p.fg))),
                Line::from(""),
            ];
            match &pr.origin {
                ProgramOrigin::Catalog(entry) => {
                    let local_match = find_local_installer(local_path, entry);
                    let (local_txt, local_col) = match local_match {
                        Some(path) => (
                            path.file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("detectado")
                                .to_string(),
                            p.ok,
                        ),
                        None => ("Não encontrado na pasta".to_string(), p.fg_muted),
                    };
                    lines.push(Line::from(vec![
                        Span::styled("ID winget: ", Style::default().fg(p.fg_muted)),
                        Span::styled(entry.winget_id, Style::default().fg(p.fg_muted)),
                    ]));
                    lines.push(Line::from(vec![
                        Span::styled("Fallback local: ", Style::default().fg(p.fg_muted)),
                        Span::styled(local_txt, Style::default().fg(local_col)),
                    ]));
                }
                ProgramOrigin::LocalFile { file_name, path, .. } => {
                    lines.push(Line::from(vec![
                        Span::styled("Arquivo local: ", Style::default().fg(p.fg_muted)),
                        Span::styled(file_name.clone(), Style::default().fg(p.ok)),
                    ]));
                    lines.push(Line::from(vec![
                        Span::styled("Caminho: ", Style::default().fg(p.fg_muted)),
                        Span::styled(path.to_string_lossy().to_string(), Style::default().fg(p.fg_muted)),
                    ]));
                }
            }
            if let ProgramInstallState::InstalledLocal(file_name) = &pr.state {
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(
                    format!("Instalado localmente via: {file_name}"),
                    Style::default().fg(p.ok),
                )));
            } else if let ProgramInstallState::Failed(err) = &pr.state {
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

    fn draw_progress_bar(&self, frame: &mut Frame, area: Rect, p: ThemePalette) {
        let Some(prog) = &self.activity_progress else {
            return;
        };

        const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
        let spin = SPINNER[self.spinner_tick % SPINNER.len()];

        let (ratio, label) = if prog.total > 0 {
            let r = (prog.current as f64 / prog.total as f64).clamp(0.0, 1.0);
            let pct = (r * 100.0).round() as usize;
            (
                r,
                format!(" {spin} {} ({}/{} • {pct}%) ", prog.label, prog.current, prog.total),
            )
        } else {
            // Oscila suavemente entre 15% e 90% para atividades indeterminadas
            let phase = (self.spinner_tick % 30) as f64;
            let wave = if phase <= 15.0 {
                phase / 15.0
            } else {
                (30.0 - phase) / 15.0
            };
            (0.15 + 0.75 * wave, format!(" {spin} {} ", prog.label))
        };

        let gauge = Gauge::default()
            .block(
                Block::default()
                    .title(" Progresso da Atividade ")
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(Style::default().fg(p.accent))
                    .style(Style::default().bg(p.surface)),
            )
            .gauge_style(Style::default().fg(p.accent).bg(p.bg).add_modifier(Modifier::BOLD))
            .ratio(ratio)
            .label(Span::styled(label, Style::default().fg(p.fg).add_modifier(Modifier::BOLD)));
        frame.render_widget(gauge, area);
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
                    ("[A] Sel. Todos".to_string(), ActionId::ProgSelectAll, false),
                    ("[D] Limpar".to_string(), ActionId::ProgClearAll, false),
                    ("[P] Pasta Local".to_string(), ActionId::ProgBrowseFolder, false),
                    ("[E] Editar Caminho".to_string(), ActionId::ProgEditFolder, false),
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
        app.poll_background_tasks();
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
