//! Instalação silenciosa de programas essenciais de terceiros via `winget`.
//!
//! # Como adicionar um novo programa no futuro
//! Basta inserir uma nova entrada `ProgramEntry` na constante `ESSENTIAL_PROGRAMS`
//! abaixo, informando o identificador exato do pacote no `winget` (`winget search`).
//! A interface gráfica gera os checkboxes automaticamente a partir desta lista.

use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::thread;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

/// Flag Win32 `CREATE_NO_WINDOW` para ocultar janelas de console durante o `winget`.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Categoria para agrupamento visual na aba de programas essenciais.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgramCategory {
    Browsers,
    UtilitiesAndProductivity,
}

/// Definição declarativa de um programa instalável via `winget`.
#[derive(Debug, Clone, Copy)]
pub struct ProgramEntry {
    pub name: &'static str,
    pub category: ProgramCategory,
    /// Identificador exato do pacote no repositório oficial do `winget`.
    pub winget_id: &'static str,
    pub description: &'static str,
}

/// Catálogo de programas essenciais prontos para instalação via `winget`.
pub const ESSENTIAL_PROGRAMS: &[ProgramEntry] = &[
    // --- Navegadores ---
    ProgramEntry {
        name: "Mozilla Firefox",
        category: ProgramCategory::Browsers,
        winget_id: "Mozilla.Firefox",
        description: "Navegador leve, focado em privacidade e baixo consumo de RAM.",
    },
    ProgramEntry {
        name: "Google Chrome",
        category: ProgramCategory::Browsers,
        winget_id: "Google.Chrome",
        description: "Navegador padrão Google Chrome.",
    },
    ProgramEntry {
        name: "Vivaldi",
        category: ProgramCategory::Browsers,
        winget_id: "Vivaldi.Vivaldi",
        description: "Navegador altamente personalizável com gerenciamento de abas.",
    },
    // --- Utilitários e Produtividade ---
    ProgramEntry {
        name: "Pacote Office (Microsoft 365)",
        category: ProgramCategory::UtilitiesAndProductivity,
        winget_id: "Microsoft.Office",
        description: "Suíte de produtividade Microsoft Office.",
    },
    ProgramEntry {
        name: "PDFgear",
        category: ProgramCategory::UtilitiesAndProductivity,
        winget_id: "PDFgear.PDFgear",
        description: "Leitor e editor de PDF leve e gratuito.",
    },
    ProgramEntry {
        name: "WinRAR",
        category: ProgramCategory::UtilitiesAndProductivity,
        winget_id: "RARLab.WinRAR",
        description: "Compactador e descompactador de arquivos.",
    },
];

/// Estado visual de instalação de cada item na interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgramInstallState {
    Idle,
    Installing,
    Installed,
    Failed(String),
}

/// Item selecionável exibido na aba "Programas Essenciais".
#[derive(Debug, Clone)]
pub struct ProgramItem {
    pub entry: &'static ProgramEntry,
    pub selected: bool,
    pub state: ProgramInstallState,
}

/// Carrega a lista de programas a partir do catálogo estático `ESSENTIAL_PROGRAMS`.
pub fn load_essential_programs() -> Vec<ProgramItem> {
    ESSENTIAL_PROGRAMS
        .iter()
        .map(|entry| ProgramItem {
            entry,
            selected: false,
            state: ProgramInstallState::Idle,
        })
        .collect()
}

/// Eventos enviados pela thread de instalação em segundo plano para a interface.
#[derive(Debug, Clone)]
pub enum InstallProgressEvent {
    Started {
        winget_id: &'static str,
        name: &'static str,
        index: usize,
        total: usize,
    },
    FinishedItem {
        winget_id: &'static str,
        result: Result<(), String>,
    },
    CompletedAll {
        success_count: usize,
        error_count: usize,
    },
}

/// Localiza o executável `winget.exe` no `PATH` ou na pasta `WindowsApps` do usuário.
fn find_winget_exe() -> PathBuf {
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        let candidate = PathBuf::from(local_app_data)
            .join("Microsoft")
            .join("WindowsApps")
            .join("winget.exe");
        if candidate.exists() {
            return candidate;
        }
    }
    PathBuf::from("winget.exe")
}

/// Verifica se o executável `winget.exe` está disponível no sistema.
pub fn is_winget_available() -> bool {
    let mut cmd = Command::new(find_winget_exe());
    cmd.arg("--version");
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    matches!(cmd.output(), Ok(out) if out.status.success())
}

/// Tenta instalar ou restaurar o `winget` (Microsoft.DesktopAppInstaller + dependências)
/// via PowerShell em segundo plano, retornando um `Receiver<Result<(), String>>`.
pub fn start_winget_install() -> Receiver<Result<(), String>> {
    let (tx, rx) = mpsc::channel();

    thread::spawn(move || {
        let script = r#"
            $ErrorActionPreference = 'Stop'
            [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

            try {
                Add-AppxPackage -RegisterByFamilyName -MainPackage Microsoft.DesktopAppInstaller_8wekyb3d8bbwe -ErrorAction Stop
            } catch {
                $tmp = Join-Path $env:TEMP 'IryonWingetSetup'
                New-Item -ItemType Directory -Force -Path $tmp | Out-Null

                $vclibs = Join-Path $tmp 'Microsoft.VCLibs.x64.14.00.Desktop.appx'
                $xaml   = Join-Path $tmp 'Microsoft.UI.Xaml.2.8.x64.appx'
                $bundle = Join-Path $tmp 'Microsoft.DesktopAppInstaller.msixbundle'

                try {
                    Invoke-WebRequest -Uri 'https://aka.ms/Microsoft.VCLibs.x64.14.00.Desktop.appx' -OutFile $vclibs -UseBasicParsing
                    Add-AppxPackage -Path $vclibs -ErrorAction SilentlyContinue
                } catch {}

                try {
                    Invoke-WebRequest -Uri 'https://github.com/microsoft/microsoft-ui-xaml/releases/download/v2.8.6/Microsoft.UI.Xaml.2.8.x64.appx' -OutFile $xaml -UseBasicParsing
                    Add-AppxPackage -Path $xaml -ErrorAction SilentlyContinue
                } catch {}

                Invoke-WebRequest -Uri 'https://aka.ms/getwinget' -OutFile $bundle -UseBasicParsing
                Add-AppxPackage -Path $bundle -ForceApplicationShutdown -ErrorAction Stop

                Remove-Item -Path $tmp -Recurse -Force -ErrorAction SilentlyContinue
            }
        "#;

        let mut cmd = Command::new("powershell.exe");
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ]);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let res = match cmd.output() {
            Ok(out) if out.status.success() => {
                if is_winget_available() {
                    Ok(())
                } else {
                    Err("O pacote foi instalado, mas o winget.exe ainda não foi registrado no WindowsApps. Reinicie o aplicativo ou faça logoff.".to_string())
                }
            }
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&output_or_empty(&out.stderr)).trim().to_string();
                let stdout = String::from_utf8_lossy(&output_or_empty(&out.stdout)).trim().to_string();
                let detail = if stderr.is_empty() { stdout } else { stderr };
                Err(if detail.is_empty() {
                    format!("Falha no PowerShell (código {:?}).", out.status.code())
                } else {
                    detail
                })
            }
            Err(e) => Err(format!("Falha ao iniciar powershell.exe: {e}")),
        };

        let _ = tx.send(res);
    });

    rx
}

fn output_or_empty(bytes: &[u8]) -> &[u8] {
    bytes
}

/// Instala silenciosamente um único pacote usando `winget.exe` diretamente.
pub fn install_program_via_winget(winget_id: &str) -> Result<(), String> {
    let mut cmd = Command::new(find_winget_exe());
    cmd.args([
        "install",
        "--id",
        winget_id,
        "--exact",
        "--silent",
        "--accept-package-agreements",
        "--accept-source-agreements",
    ]);

    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd
        .output()
        .map_err(|e| format!("Falha ao executar winget.exe: {e}"))?;

    if output.status.success() {
        return Ok(());
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let combined = format!("{stdout}\n{stderr}");

    // Códigos/mensagens comuns do winget quando o pacote já está instalado e atualizado
    if combined.contains("No applicable update found")
        || combined.contains("already installed")
        || combined.contains("Nenhuma atualização aplicável")
        || combined.contains("já está instalado")
    {
        return Ok(());
    }

    let detail = if stderr.trim().is_empty() {
        stdout.trim().to_string()
    } else {
        stderr.trim().to_string()
    };

    Err(if detail.is_empty() {
        format!("Código de saída {:?}", output.status.code())
    } else {
        detail
    })
}

/// Inicia a instalação em lote dos programas selecionados em uma thread separada,
/// retornando um `Receiver<InstallProgressEvent>` para a GUI acompanhar sem travar.
pub fn start_batch_install(entries: Vec<&'static ProgramEntry>) -> Receiver<InstallProgressEvent> {
    let (tx, rx) = mpsc::channel();

    thread::spawn(move || {
        let total = entries.len();
        let mut success_count = 0usize;
        let mut error_count = 0usize;

        for (idx, entry) in entries.into_iter().enumerate() {
            let _ = tx.send(InstallProgressEvent::Started {
                winget_id: entry.winget_id,
                name: entry.name,
                index: idx + 1,
                total,
            });

            let result = install_program_via_winget(entry.winget_id);
            if result.is_ok() {
                success_count += 1;
            } else {
                error_count += 1;
            }

            let _ = tx.send(InstallProgressEvent::FinishedItem {
                winget_id: entry.winget_id,
                result,
            });
        }

        let _ = tx.send(InstallProgressEvent::CompletedAll {
            success_count,
            error_count,
        });
    });

    rx
}
