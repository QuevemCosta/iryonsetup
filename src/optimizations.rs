//! Definição, leitura de estado (bidirecional) e aplicação das otimizações
//! do Windows 10 e Windows 11.
//!
//! # Como adicionar uma nova otimização no futuro
//! 1. Adicione uma nova variante ao enum `OptimizationId`.
//! 2. Inclua a entrada correspondente em `all_optimizations_for_os()`.
//! 3. Implemente a leitura de estado atual em `is_applied()` e a aplicação/reversão
//!    em `set_applied()`.

use crate::os::WindowsVersion;
use std::sync::mpsc::{self, Receiver};
use std::thread;

use crate::system::powershell::{
    is_any_appx_installed, remove_appx_packages, set_service_disabled,
};
use crate::system::registry::{
    delete_value_if_exists, read_binary, read_dword, read_string, write_binary, write_dword,
    write_string, RegRoot,
};

/// Categoria visual para agrupar as otimizações na interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptimizationScope {
    /// Aplicável tanto no Windows 10 quanto no Windows 11.
    Common,
    /// Exclusivo do Windows 10.
    Windows10,
    /// Exclusivo do Windows 11.
    Windows11,
}

/// Identificador único de cada otimização suportada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptimizationId {
    // --- Comuns (Windows 10 e 11) ---
    DisableTelemetry,
    DisableTransparency,
    OptimizeVisualEffects,
    HideTaskbarSearch,

    // --- Exclusivos Windows 10 ---
    Win10RemoveBloatware,
    Win10DisableNewsAndInterests,
    Win10DisableCortana,

    // --- Exclusivos Windows 11 ---
    Win11DisableWidgets,
    Win11DisableCopilot,
    Win11DisableTeamsChat,
    Win11RemoveHeavyApps,
}

/// Metadados e estado de uma otimização exibida na tela.
#[derive(Debug, Clone)]
pub struct OptimizationItem {
    pub id: OptimizationId,
    pub scope: OptimizationScope,
    pub title: &'static str,
    pub description: &'static str,
    /// Indica se a alteração exige reinício do `explorer.exe` ou do sistema.
    pub requires_explorer_restart: bool,
    /// Estado lido do sistema na inicialização (para detectar alterações pendentes).
    pub initial_state: bool,
    /// Estado atual do checkbox na interface.
    pub checked: bool,
}

/// Máscara binária `UserPreferencesMask` para manter apenas:
/// - "Abrir caixa de combinação deslizando" (bit 0x04 no byte 0)
/// - Demais animações e sombras desativadas.
const VISUAL_FX_MASK: [u8; 8] = [0x94, 0x12, 0x03, 0x80, 0x10, 0x00, 0x00, 0x00];

/// Padrões de pacotes Appx removidos no Windows 10.
const WIN10_BLOATWARE_APPX: &[&str] = &[
    "Microsoft.Xbox*",
    "Microsoft.BingWeather",
    "Microsoft.BingNews",
    "Microsoft.Getstarted",
    "Microsoft.Microsoft3DViewer",
    "Microsoft.3DBuilder",
    "Microsoft.GetHelp",
    "Microsoft.WindowsFeedbackHub",
    "Microsoft.ZuneMusic",
    "Microsoft.ZuneVideo",
];

/// Padrões de pacotes Appx pesados removidos no Windows 11 (foco em economia de RAM).
const WIN11_HEAVY_APPX: &[&str] = &[
    "Microsoft.YourPhone",
    "Microsoft.549981C3F5F10", // Cortana
    "Clipchamp.Clipchamp",
    "Microsoft.Xbox*",
    "Microsoft.BingWeather",
    "Microsoft.BingNews",
    "Microsoft.Windows.DevHome",
    "Microsoft.Copilot",
];

/// Retorna a lista de otimizações pertinentes à versão do Windows detectada,
/// já com o estado atual do sistema preenchido em cada checkbox.
pub fn load_optimizations_for_os(os: WindowsVersion) -> Vec<OptimizationItem> {
    let mut items = vec![
        OptimizationItem {
            id: OptimizationId::DisableTelemetry,
            scope: OptimizationScope::Common,
            title: "Desativar Telemetria e Diagnóstico",
            description: "Define AllowTelemetry = 0 e desativa o serviço DiagTrack.",
            requires_explorer_restart: false,
            initial_state: false,
            checked: false,
        },
        OptimizationItem {
            id: OptimizationId::DisableTransparency,
            scope: OptimizationScope::Common,
            title: "Desabilitar Efeitos de Transparência",
            description: "Define EnableTransparency = 0 para reduzir uso de GPU/RAM.",
            requires_explorer_restart: false,
            initial_state: false,
            checked: false,
        },
        OptimizationItem {
            id: OptimizationId::OptimizeVisualEffects,
            scope: OptimizationScope::Common,
            title: "Otimizar Efeitos Visuais (Desempenho)",
            description: "Mantém apenas combo box deslizante, miniaturas e fontes suavizadas.",
            requires_explorer_restart: true,
            initial_state: false,
            checked: false,
        },
        OptimizationItem {
            id: OptimizationId::HideTaskbarSearch,
            scope: OptimizationScope::Common,
            title: "Ocultar Pesquisa da Barra de Tarefas",
            description: "Define SearchboxTaskbarMode = 0 para ocultar a caixa/ícone de pesquisa.",
            requires_explorer_restart: true,
            initial_state: false,
            checked: false,
        },
    ];

    if os.is_win10() {
        items.extend([
            OptimizationItem {
                id: OptimizationId::Win10RemoveBloatware,
                scope: OptimizationScope::Windows10,
                title: "Remover Bloatware Nativo (Appx)",
                description: "Desinstala Xbox, Clima, Notícias, Dicas, 3D Viewer e similares.",
                requires_explorer_restart: false,
                initial_state: false,
                checked: false,
            },
            OptimizationItem {
                id: OptimizationId::Win10DisableNewsAndInterests,
                scope: OptimizationScope::Windows10,
                title: "Desativar Notícias e Interesses",
                description: "Oculta e desativa o feed da barra de tarefas (ShellFeedsTaskbarViewMode).",
                requires_explorer_restart: true,
                initial_state: false,
                checked: false,
            },
            OptimizationItem {
                id: OptimizationId::Win10DisableCortana,
                scope: OptimizationScope::Windows10,
                title: "Desativar Cortana",
                description: "Bloqueia inicialização e execução em segundo plano (AllowCortana = 0).",
                requires_explorer_restart: false,
                initial_state: false,
                checked: false,
            },
        ]);
    }

    if os.is_win11() {
        items.extend([
            OptimizationItem {
                id: OptimizationId::Win11DisableWidgets,
                scope: OptimizationScope::Windows11,
                title: "Desativar Widgets",
                description: "Remove/oculta o painel de Widgets da barra de tarefas (TaskbarDa = 0).",
                requires_explorer_restart: true,
                initial_state: false,
                checked: false,
            },
            OptimizationItem {
                id: OptimizationId::Win11DisableCopilot,
                scope: OptimizationScope::Windows11,
                title: "Desativar Copilot",
                description: "Desabilita o botão e a política do Windows Copilot (TurnOffWindowsCopilot = 1).",
                requires_explorer_restart: true,
                initial_state: false,
                checked: false,
            },
            OptimizationItem {
                id: OptimizationId::Win11DisableTeamsChat,
                scope: OptimizationScope::Windows11,
                title: "Desativar e Remover Teams (Chat)",
                description: "Oculta o ícone da barra (TaskbarMn = 0) e remove o pacote MicrosoftTeams.",
                requires_explorer_restart: true,
                initial_state: false,
                checked: false,
            },
            OptimizationItem {
                id: OptimizationId::Win11RemoveHeavyApps,
                scope: OptimizationScope::Windows11,
                title: "Desinstalar Apps Nativos Pesados",
                description: "Remove Vincular ao Celular, Cortana, Clipchamp, Xbox e Clima.",
                requires_explorer_restart: false,
                initial_state: false,
                checked: false,
            },
        ]);
    }

    // Leitura bidirecional: sincroniza cada checkbox com o estado real do sistema
    for item in &mut items {
        let state = is_applied(item.id);
        item.initial_state = state;
        item.checked = state;
    }

    items
}

/// Verifica se determinada otimização já está aplicada no sistema atual.
pub fn is_applied(id: OptimizationId) -> bool {
    match id {
        OptimizationId::DisableTelemetry => {
            let reg_off = read_dword(
                RegRoot::Hklm,
                r"SOFTWARE\Policies\Microsoft\Windows\DataCollection",
                "AllowTelemetry",
            ) == Some(0);
            let svc_disabled = read_dword(
                RegRoot::Hklm,
                r"SYSTEM\CurrentControlSet\Services\DiagTrack",
                "Start",
            ) == Some(4);
            reg_off && svc_disabled
        }
        OptimizationId::DisableTransparency => {
            read_dword(
                RegRoot::Hkcu,
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                "EnableTransparency",
            ) == Some(0)
        }
        OptimizationId::HideTaskbarSearch => {
            read_dword(
                RegRoot::Hkcu,
                r"Software\Microsoft\Windows\CurrentVersion\Search",
                "SearchboxTaskbarMode",
            ) == Some(0)
        }
        OptimizationId::OptimizeVisualEffects => {
            let vfx_key = r"Software\Microsoft\Windows\CurrentVersion\Explorer\VisualEffects";
            let adv_key = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
            let dwm_key = r"Software\Microsoft\Windows\DWM";
            let desktop_key = r"Control Panel\Desktop";
            let metrics_key = r"Control Panel\Desktop\WindowMetrics";

            let custom = read_dword(RegRoot::Hkcu, vfx_key, "VisualFXSetting") == Some(3);
            let thumbnails_on = read_dword(RegRoot::Hkcu, adv_key, "IconsOnly") == Some(0);
            let taskbar_anim_off =
                read_dword(RegRoot::Hkcu, adv_key, "TaskbarAnimations") == Some(0);
            let alpha_select_off =
                read_dword(RegRoot::Hkcu, adv_key, "ListviewAlphaSelect") == Some(0);
            let listview_shadow_off =
                read_dword(RegRoot::Hkcu, adv_key, "ListviewShadow") == Some(0);
            let aero_peek_off = read_dword(RegRoot::Hkcu, dwm_key, "EnableAeroPeek") == Some(0);
            let save_thumbs_off =
                read_dword(RegRoot::Hkcu, dwm_key, "AlwaysHibernateThumbnails") == Some(0);
            let drag_full_off =
                read_string(RegRoot::Hkcu, desktop_key, "DragFullWindows").as_deref() == Some("0");
            let min_animate_off =
                read_string(RegRoot::Hkcu, metrics_key, "MinAnimate").as_deref() == Some("0");
            let font_smooth_on =
                read_string(RegRoot::Hkcu, desktop_key, "FontSmoothing").as_deref() == Some("2");
            let mask_ok = read_binary(RegRoot::Hkcu, desktop_key, "UserPreferencesMask")
                .map(|b| {
                    b.len() >= 4
                        && (b[0] & 0x0E) == 0x04
                        && (b[1] & 0x2C) == 0x00
                        && (b[2] & 0x04) == 0x00
                        && (b.get(4).copied().unwrap_or(0) & 0x02) == 0x00
                })
                .unwrap_or(false);

            custom
                && thumbnails_on
                && taskbar_anim_off
                && alpha_select_off
                && listview_shadow_off
                && aero_peek_off
                && save_thumbs_off
                && drag_full_off
                && min_animate_off
                && font_smooth_on
                && mask_ok
        }
        OptimizationId::Win10RemoveBloatware => !is_any_appx_installed(WIN10_BLOATWARE_APPX),
        OptimizationId::Win10DisableNewsAndInterests => {
            read_dword(
                RegRoot::Hkcu,
                r"Software\Microsoft\Windows\CurrentVersion\Feeds",
                "ShellFeedsTaskbarViewMode",
            ) == Some(2)
        }
        OptimizationId::Win10DisableCortana => {
            read_dword(
                RegRoot::Hklm,
                r"SOFTWARE\Policies\Microsoft\Windows\Windows Search",
                "AllowCortana",
            ) == Some(0)
        }
        OptimizationId::Win11DisableWidgets => {
            read_dword(
                RegRoot::Hkcu,
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
                "TaskbarDa",
            ) == Some(0)
        }
        OptimizationId::Win11DisableCopilot => {
            read_dword(
                RegRoot::Hkcu,
                r"Software\Policies\Microsoft\Windows\WindowsCopilot",
                "TurnOffWindowsCopilot",
            ) == Some(1)
        }
        OptimizationId::Win11DisableTeamsChat => {
            let hidden = read_dword(
                RegRoot::Hkcu,
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
                "TaskbarMn",
            ) == Some(0);
            let removed = !is_any_appx_installed(&["MicrosoftTeams*"]);
            hidden && removed
        }
        OptimizationId::Win11RemoveHeavyApps => !is_any_appx_installed(WIN11_HEAVY_APPX),
    }
}

/// Aplica (`enable = true`) ou reverte (`enable = false`) uma otimização específica.
pub fn set_applied(id: OptimizationId, enable: bool) -> Result<(), String> {
    match id {
        OptimizationId::DisableTelemetry => {
            let subkey = r"SOFTWARE\Policies\Microsoft\Windows\DataCollection";
            if enable {
                write_dword(RegRoot::Hklm, subkey, "AllowTelemetry", 0)
                    .map_err(|e| format!("Telemetria (Registro): {e}"))?;
            } else {
                delete_value_if_exists(RegRoot::Hklm, subkey, "AllowTelemetry")
                    .map_err(|e| format!("Telemetria (Registro): {e}"))?;
            }
            set_service_disabled("DiagTrack", enable)
                .map_err(|e| format!("Serviço DiagTrack: {e}"))?;
            Ok(())
        }
        OptimizationId::DisableTransparency => {
            let val = if enable { 0 } else { 1 };
            write_dword(
                RegRoot::Hkcu,
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                "EnableTransparency",
                val,
            )
            .map_err(|e| format!("Transparência: {e}"))
        }
        OptimizationId::HideTaskbarSearch => {
            // 0 = Oculto, 2 = Caixa de pesquisa padrão
            let val = if enable { 0 } else { 2 };
            write_dword(
                RegRoot::Hkcu,
                r"Software\Microsoft\Windows\CurrentVersion\Search",
                "SearchboxTaskbarMode",
                val,
            )
            .map_err(|e| format!("Pesquisa da Barra de Tarefas: {e}"))
        }
        OptimizationId::OptimizeVisualEffects => {
            let vfx_key = r"Software\Microsoft\Windows\CurrentVersion\Explorer\VisualEffects";
            let adv_key = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
            let dwm_key = r"Software\Microsoft\Windows\DWM";
            let desktop_key = r"Control Panel\Desktop";
            let metrics_key = r"Control Panel\Desktop\WindowMetrics";

            if enable {
                // 3 = Personalizado (apenas combo box deslizante, miniaturas e fontes suavizadas)
                write_dword(RegRoot::Hkcu, vfx_key, "VisualFXSetting", 3)
                    .map_err(|e| format!("VisualFXSetting: {e}"))?;
                write_binary(RegRoot::Hkcu, desktop_key, "UserPreferencesMask", &VISUAL_FX_MASK)
                    .map_err(|e| format!("UserPreferencesMask: {e}"))?;

                // Explorer\Advanced
                write_dword(RegRoot::Hkcu, adv_key, "IconsOnly", 0)
                    .map_err(|e| format!("IconsOnly: {e}"))?;
                write_dword(RegRoot::Hkcu, adv_key, "TaskbarAnimations", 0)
                    .map_err(|e| format!("TaskbarAnimations: {e}"))?;
                write_dword(RegRoot::Hkcu, adv_key, "ListviewAlphaSelect", 0)
                    .map_err(|e| format!("ListviewAlphaSelect: {e}"))?;
                write_dword(RegRoot::Hkcu, adv_key, "ListviewShadow", 0)
                    .map_err(|e| format!("ListviewShadow: {e}"))?;

                // DWM (Peek e miniaturas da barra de tarefas)
                write_dword(RegRoot::Hkcu, dwm_key, "EnableAeroPeek", 0)
                    .map_err(|e| format!("EnableAeroPeek: {e}"))?;
                write_dword(RegRoot::Hkcu, dwm_key, "AlwaysHibernateThumbnails", 0)
                    .map_err(|e| format!("AlwaysHibernateThumbnails: {e}"))?;

                // Arrastar conteúdo da janela, minimizar/maximizar e suavização de fontes
                write_string(RegRoot::Hkcu, desktop_key, "DragFullWindows", "0")
                    .map_err(|e| format!("DragFullWindows: {e}"))?;
                write_string(RegRoot::Hkcu, metrics_key, "MinAnimate", "0")
                    .map_err(|e| format!("MinAnimate: {e}"))?;
                write_string(RegRoot::Hkcu, desktop_key, "FontSmoothing", "2")
                    .map_err(|e| format!("FontSmoothing: {e}"))?;
            } else {
                // 0 = Deixar o Windows escolher a melhor opção para o computador
                write_dword(RegRoot::Hkcu, vfx_key, "VisualFXSetting", 0)
                    .map_err(|e| format!("VisualFXSetting: {e}"))?;
                write_dword(RegRoot::Hkcu, adv_key, "IconsOnly", 0)
                    .map_err(|e| format!("IconsOnly: {e}"))?;
                write_dword(RegRoot::Hkcu, adv_key, "TaskbarAnimations", 1)
                    .map_err(|e| format!("TaskbarAnimations: {e}"))?;
                write_dword(RegRoot::Hkcu, adv_key, "ListviewAlphaSelect", 1)
                    .map_err(|e| format!("ListviewAlphaSelect: {e}"))?;
                write_dword(RegRoot::Hkcu, adv_key, "ListviewShadow", 1)
                    .map_err(|e| format!("ListviewShadow: {e}"))?;
                write_dword(RegRoot::Hkcu, dwm_key, "EnableAeroPeek", 1)
                    .map_err(|e| format!("EnableAeroPeek: {e}"))?;
                write_dword(RegRoot::Hkcu, dwm_key, "AlwaysHibernateThumbnails", 1)
                    .map_err(|e| format!("AlwaysHibernateThumbnails: {e}"))?;
                write_string(RegRoot::Hkcu, desktop_key, "DragFullWindows", "1")
                    .map_err(|e| format!("DragFullWindows: {e}"))?;
                write_string(RegRoot::Hkcu, metrics_key, "MinAnimate", "1")
                    .map_err(|e| format!("MinAnimate: {e}"))?;
                write_string(RegRoot::Hkcu, desktop_key, "FontSmoothing", "2")
                    .map_err(|e| format!("FontSmoothing: {e}"))?;
            }

            apply_visual_effects_spi(enable);
            Ok(())
        }
        OptimizationId::Win10RemoveBloatware => {
            if enable {
                remove_appx_packages(WIN10_BLOATWARE_APPX)
            } else {
                // Pacotes Appx desinstalados não são reinstalados automaticamente ao desmarcar
                Ok(())
            }
        }
        OptimizationId::Win10DisableNewsAndInterests => {
            let feeds_key = r"Software\Microsoft\Windows\CurrentVersion\Feeds";
            let policy_key = r"SOFTWARE\Policies\Microsoft\Windows\Windows Feeds";
            if enable {
                write_dword(RegRoot::Hkcu, feeds_key, "ShellFeedsTaskbarViewMode", 2)
                    .map_err(|e| format!("Feeds (HKCU): {e}"))?;
                write_dword(RegRoot::Hklm, policy_key, "EnableFeeds", 0)
                    .map_err(|e| format!("Feeds (Policy): {e}"))?;
            } else {
                write_dword(RegRoot::Hkcu, feeds_key, "ShellFeedsTaskbarViewMode", 0)
                    .map_err(|e| format!("Feeds (HKCU): {e}"))?;
                delete_value_if_exists(RegRoot::Hklm, policy_key, "EnableFeeds")
                    .map_err(|e| format!("Feeds (Policy): {e}"))?;
            }
            Ok(())
        }
        OptimizationId::Win10DisableCortana => {
            let subkey = r"SOFTWARE\Policies\Microsoft\Windows\Windows Search";
            if enable {
                write_dword(RegRoot::Hklm, subkey, "AllowCortana", 0)
                    .map_err(|e| format!("Cortana: {e}"))
            } else {
                delete_value_if_exists(RegRoot::Hklm, subkey, "AllowCortana")
                    .map_err(|e| format!("Cortana: {e}"))
            }
        }
        OptimizationId::Win11DisableWidgets => {
            let val = if enable { 0 } else { 1 };
            write_dword(
                RegRoot::Hkcu,
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
                "TaskbarDa",
                val,
            )
            .map_err(|e| format!("Widgets (TaskbarDa): {e}"))
        }
        OptimizationId::Win11DisableCopilot => {
            let subkey = r"Software\Policies\Microsoft\Windows\WindowsCopilot";
            let hklm_subkey = r"SOFTWARE\Policies\Microsoft\Windows\WindowsCopilot";
            if enable {
                write_dword(RegRoot::Hkcu, subkey, "TurnOffWindowsCopilot", 1)
                    .map_err(|e| format!("Copilot (HKCU): {e}"))?;
                write_dword(RegRoot::Hklm, hklm_subkey, "TurnOffWindowsCopilot", 1)
                    .map_err(|e| format!("Copilot (HKLM): {e}"))?;
            } else {
                delete_value_if_exists(RegRoot::Hkcu, subkey, "TurnOffWindowsCopilot")
                    .map_err(|e| format!("Copilot (HKCU): {e}"))?;
                delete_value_if_exists(RegRoot::Hklm, hklm_subkey, "TurnOffWindowsCopilot")
                    .map_err(|e| format!("Copilot (HKLM): {e}"))?;
            }
            Ok(())
        }
        OptimizationId::Win11DisableTeamsChat => {
            let val = if enable { 0 } else { 1 };
            write_dword(
                RegRoot::Hkcu,
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
                "TaskbarMn",
                val,
            )
            .map_err(|e| format!("Teams Chat (TaskbarMn): {e}"))?;

            if enable {
                remove_appx_packages(&["MicrosoftTeams*"])?;
            }
            Ok(())
        }
        OptimizationId::Win11RemoveHeavyApps => {
            if enable {
                remove_appx_packages(WIN11_HEAVY_APPX)
            } else {
                Ok(())
            }
        }
    }
}

/// Resultado consolidado da aplicação em lote das otimizações.
#[derive(Debug, Default)]
pub struct ApplySummary {
    pub applied_count: usize,
    pub needs_explorer_restart: bool,
    pub errors: Vec<String>,
}

/// Eventos de progresso emitidos durante a aplicação assíncrona das otimizações.
#[derive(Debug)]
pub enum OptProgressEvent {
    Started {
        title: &'static str,
        index: usize,
        total: usize,
    },
    ItemSucceeded {
        id: OptimizationId,
        new_state: bool,
    },
    Completed(ApplySummary),
}

/// Aplica as alterações pendentes em uma thread em segundo plano, emitindo eventos
/// de progresso para atualizar a barra de progresso na interface.
pub fn start_apply_pending_changes(items: Vec<OptimizationItem>) -> Receiver<OptProgressEvent> {
    let (tx, rx) = mpsc::channel();

    thread::spawn(move || {
        let pending: Vec<OptimizationItem> = items
            .into_iter()
            .filter(|item| item.checked != item.initial_state)
            .collect();
        let total = pending.len();
        let mut summary = ApplySummary::default();

        for (idx, item) in pending.into_iter().enumerate() {
            let _ = tx.send(OptProgressEvent::Started {
                title: item.title,
                index: idx + 1,
                total,
            });

            match set_applied(item.id, item.checked) {
                Ok(()) => {
                    summary.applied_count += 1;
                    if item.requires_explorer_restart {
                        summary.needs_explorer_restart = true;
                    }
                    let _ = tx.send(OptProgressEvent::ItemSucceeded {
                        id: item.id,
                        new_state: item.checked,
                    });
                }
                Err(err) => {
                    summary.errors.push(format!("{}: {err}", item.title));
                }
            }
        }

        let _ = tx.send(OptProgressEvent::Completed(summary));
    });

    rx
}

/// Aplica apenas as otimizações cujo estado atual no checkbox difere do `initial_state`.
/// Atualiza `initial_state` em caso de sucesso.
pub fn apply_pending_changes(items: &mut [OptimizationItem]) -> ApplySummary {
    let mut summary = ApplySummary::default();

    for item in items.iter_mut() {
        if item.checked == item.initial_state {
            continue;
        }

        match set_applied(item.id, item.checked) {
            Ok(()) => {
                item.initial_state = item.checked;
                summary.applied_count += 1;
                if item.requires_explorer_restart {
                    summary.needs_explorer_restart = true;
                }
            }
            Err(err) => {
                summary.errors.push(format!("{}: {err}", item.title));
            }
        }
    }

    summary
}

/// Aplica os efeitos visuais na sessão atual via `SystemParametersInfoW` para que
/// o Windows e a janela "Opções de Desempenho" reflitam as alterações imediatamente.
#[cfg(windows)]
fn apply_visual_effects_spi(enable: bool) {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr::null_mut;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, ANIMATIONINFO, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE,
        SPI_SETANIMATION, SPI_SETCLIENTAREAANIMATION, SPI_SETCOMBOBOXANIMATION,
        SPI_SETCURSORSHADOW, SPI_SETDRAGFULLWINDOWS, SPI_SETDROPSHADOW, SPI_SETFONTSMOOTHING,
        SPI_SETLISTBOXSMOOTHSCROLLING, SPI_SETMENUANIMATION, SPI_SETSELECTIONFADE,
        SPI_SETTOOLTIPANIMATION,
    };

    let flags = SPIF_UPDATEINIFILE | SPIF_SENDCHANGE;
    let off_or_on = if enable { 0usize } else { 1usize } as *mut c_void;
    let always_on = 1usize as *mut c_void;

    let mut anim = ANIMATIONINFO {
        cbSize: size_of::<ANIMATIONINFO>() as u32,
        iMinAnimate: if enable { 0 } else { 1 },
    };

    unsafe {
        // Mantidos ativos quando otimizado
        SystemParametersInfoW(SPI_SETCOMBOBOXANIMATION, 0, always_on, flags);
        SystemParametersInfoW(SPI_SETFONTSMOOTHING, 1, null_mut(), flags);

        // Desativados quando otimizado (reativados ao reverter)
        SystemParametersInfoW(
            SPI_SETANIMATION,
            size_of::<ANIMATIONINFO>() as u32,
            &mut anim as *mut ANIMATIONINFO as *mut c_void,
            flags,
        );
        SystemParametersInfoW(
            SPI_SETDRAGFULLWINDOWS,
            if enable { 0 } else { 1 },
            null_mut(),
            flags,
        );
        SystemParametersInfoW(SPI_SETCLIENTAREAANIMATION, 0, off_or_on, flags);
        SystemParametersInfoW(SPI_SETSELECTIONFADE, 0, off_or_on, flags);
        SystemParametersInfoW(SPI_SETTOOLTIPANIMATION, 0, off_or_on, flags);
        SystemParametersInfoW(SPI_SETMENUANIMATION, 0, off_or_on, flags);
        SystemParametersInfoW(SPI_SETDROPSHADOW, 0, off_or_on, flags);
        SystemParametersInfoW(SPI_SETCURSORSHADOW, 0, off_or_on, flags);
        SystemParametersInfoW(SPI_SETLISTBOXSMOOTHSCROLLING, 0, off_or_on, flags);
    }
}

#[cfg(not(windows))]
fn apply_visual_effects_spi(_enable: bool) {}
