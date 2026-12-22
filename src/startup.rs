//! Gerenciamento de aplicativos configurados para iniciar junto com o Windows.
//!
//! Lê as entradas das chaves `Run` (`HKCU`, `HKLM` e `HKLM\WOW6432Node`) e
//! controla o estado Ativo/Desativado através de `StartupApproved` — o mesmo
//! mecanismo nativo usado pelo Gerenciador de Tarefas do Windows (não destrutivo).

use crate::system::registry::{list_string_values, read_binary, write_binary, RegRoot};

/// Origem da entrada de inicialização no Registro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupScope {
    CurrentUserRun,
    LocalMachineRun,
    LocalMachineRun32,
}

impl StartupScope {
    pub fn label(self) -> &'static str {
        match self {
            Self::CurrentUserRun => "Usuário (HKCU)",
            Self::LocalMachineRun => "Sistema (HKLM)",
            Self::LocalMachineRun32 => "Sistema 32-bit",
        }
    }

    fn root(self) -> RegRoot {
        match self {
            Self::CurrentUserRun => RegRoot::Hkcu,
            Self::LocalMachineRun | Self::LocalMachineRun32 => RegRoot::Hklm,
        }
    }

    fn run_subkey(self) -> &'static str {
        match self {
            Self::CurrentUserRun => r"Software\Microsoft\Windows\CurrentVersion\Run",
            Self::LocalMachineRun => r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run",
            Self::LocalMachineRun32 => r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
        }
    }

    fn approved_subkey(self) -> &'static str {
        match self {
            Self::CurrentUserRun => {
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
            }
            Self::LocalMachineRun => {
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
            }
            Self::LocalMachineRun32 => {
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32"
            }
        }
    }
}

/// Representa um aplicativo encontrado na inicialização do Windows.
#[derive(Debug, Clone)]
pub struct StartupItem {
    pub name: String,
    pub command: String,
    pub scope: StartupScope,
    pub initial_enabled: bool,
    pub enabled: bool,
}

/// Lê o estado em `StartupApproved` (byte 0: par/0x02 = ativo, ímpar/0x03 = desativado).
fn is_startup_enabled(scope: StartupScope, name: &str) -> bool {
    match read_binary(scope.root(), scope.approved_subkey(), name) {
        Some(bytes) if !bytes.is_empty() => bytes[0] % 2 == 0,
        _ => true,
    }
}

/// Grava o estado em `StartupApproved` usando o formato binário de 12 bytes do Windows.
fn set_startup_enabled(scope: StartupScope, name: &str, enabled: bool) -> Result<(), String> {
    let mut bytes = [0u8; 12];
    bytes[0] = if enabled { 0x02 } else { 0x03 };

    write_binary(scope.root(), scope.approved_subkey(), name, &bytes)
        .map_err(|e| format!("Falha ao atualizar '{name}' ({}): {e}", scope.label()))
}

/// Carrega todos os aplicativos configurados para iniciar com o Windows.
pub fn load_startup_items() -> Vec<StartupItem> {
    let scopes = [
        StartupScope::CurrentUserRun,
        StartupScope::LocalMachineRun,
        StartupScope::LocalMachineRun32,
    ];

    let mut items = Vec::new();
    for scope in scopes {
        for (name, command) in list_string_values(scope.root(), scope.run_subkey()) {
            if name.trim().is_empty() {
                continue;
            }
            let enabled = is_startup_enabled(scope, &name);
            items.push(StartupItem {
                name,
                command,
                scope,
                initial_enabled: enabled,
                enabled,
            });
        }
    }

    items.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    items
}

/// Aplica as alterações pendentes nos itens de inicialização e retorna a contagem aplicada.
pub fn apply_startup_changes(items: &mut [StartupItem]) -> Result<usize, String> {
    let mut changed = 0usize;
    let mut errors = Vec::new();

    for item in items.iter_mut() {
        if item.enabled == item.initial_enabled {
            continue;
        }
        match set_startup_enabled(item.scope, &item.name, item.enabled) {
            Ok(()) => {
                item.initial_enabled = item.enabled;
                changed += 1;
            }
            Err(err) => errors.push(err),
        }
    }

    if errors.is_empty() {
        Ok(changed)
    } else {
        Err(errors.join("\n"))
    }
}
