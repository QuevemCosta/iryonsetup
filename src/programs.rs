//! Instalação silenciosa de programas essenciais de terceiros via `winget`.
//!
//! # Como adicionar um novo programa no futuro
//! Basta inserir uma nova entrada `ProgramEntry` na constante `ESSENTIAL_PROGRAMS`
//! abaixo, informando o identificador exato do pacote no `winget` (`winget search`).
//! A interface gráfica gera os checkboxes automaticamente a partir desta lista.

use std::path::{Path, PathBuf};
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

/// Definição declarativa de um programa instalável via `winget` com fallback local.
#[derive(Debug, Clone, Copy)]
pub struct ProgramEntry {
    pub name: &'static str,
    pub category: ProgramCategory,
    /// Identificador exato do pacote no repositório oficial do `winget`.
    pub winget_id: &'static str,
    pub description: &'static str,
    /// Palavras-chave (em minúsculas) para localizar o instalador `.exe`/`.msi` na pasta local.
    pub local_keywords: &'static [&'static str],
    /// Argumentos silenciosos padrão quando o instalador local for `.exe`.
    pub silent_args: &'static [&'static str],
}

/// Catálogo de programas essenciais prontos para instalação via `winget` ou pasta local.
pub const ESSENTIAL_PROGRAMS: &[ProgramEntry] = &[
    // --- Navegadores ---
    ProgramEntry {
        name: "Mozilla Firefox",
        category: ProgramCategory::Browsers,
        winget_id: "Mozilla.Firefox",
        description: "Navegador leve, focado em privacidade e baixo consumo de RAM.",
        local_keywords: &["firefox"],
        silent_args: &["-ms"],
    },
    ProgramEntry {
        name: "Google Chrome",
        category: ProgramCategory::Browsers,
        winget_id: "Google.Chrome",
        description: "Navegador padrão Google Chrome.",
        local_keywords: &["chrome", "googlechrome"],
        silent_args: &["/silent", "/install"],
    },
    ProgramEntry {
        name: "Vivaldi",
        category: ProgramCategory::Browsers,
        winget_id: "Vivaldi.Vivaldi",
        description: "Navegador altamente personalizável com gerenciamento de abas.",
        local_keywords: &["vivaldi"],
        silent_args: &["--vivaldi-silent", "--do-not-launch-chrome"],
    },
    // --- Utilitários e Produtividade ---
    ProgramEntry {
        name: "Pacote Office (Microsoft 365)",
        category: ProgramCategory::UtilitiesAndProductivity,
        winget_id: "Microsoft.Office",
        description: "Suíte de produtividade Microsoft Office.",
        local_keywords: &["office", "microsoft365", "o365"],
        silent_args: &["/quiet"],
    },
    ProgramEntry {
        name: "PDFgear",
        category: ProgramCategory::UtilitiesAndProductivity,
        winget_id: "PDFgear.PDFgear",
        description: "Leitor e editor de PDF leve e gratuito.",
        local_keywords: &["pdfgear"],
        silent_args: &["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"],
    },
    ProgramEntry {
        name: "WinRAR",
        category: ProgramCategory::UtilitiesAndProductivity,
        winget_id: "RARLab.WinRAR",
        description: "Compactador e descompactador de arquivos.",
        local_keywords: &["winrar", "wrar"],
        silent_args: &["/S"],
    },
];

/// Origem bem-sucedida da instalação de um programa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallSource {
    Winget,
    Local(String),
}

/// Estado visual de instalação de cada item na interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgramInstallState {
    Idle,
    Installing,
    Installed,
    InstalledLocal(String),
    Failed(String),
}

/// Origem de um item na lista de programas: catálogo oficial (`winget` + fallback)
/// ou executável local encontrado diretamente na pasta do usuário.
#[derive(Debug, Clone)]
pub enum ProgramOrigin {
    Catalog(&'static ProgramEntry),
    LocalFile {
        name: String,
        file_name: String,
        path: PathBuf,
    },
}

/// Item selecionável exibido na aba "Programas Essenciais".
#[derive(Debug, Clone)]
pub struct ProgramItem {
    pub origin: ProgramOrigin,
    pub selected: bool,
    pub state: ProgramInstallState,
}

impl ProgramItem {
    pub fn id(&self) -> String {
        match &self.origin {
            ProgramOrigin::Catalog(entry) => entry.winget_id.to_string(),
            ProgramOrigin::LocalFile { file_name, .. } => format!("local:{}", file_name.to_lowercase()),
        }
    }

    pub fn name(&self) -> &str {
        match &self.origin {
            ProgramOrigin::Catalog(entry) => entry.name,
            ProgramOrigin::LocalFile { name, .. } => name.as_str(),
        }
    }

    pub fn category_tag(&self) -> &str {
        match &self.origin {
            ProgramOrigin::Catalog(entry) => match entry.category {
                ProgramCategory::Browsers => "Nav",
                ProgramCategory::UtilitiesAndProductivity => "Util",
            },
            ProgramOrigin::LocalFile { .. } => "Local",
        }
    }

    pub fn description(&self) -> &str {
        match &self.origin {
            ProgramOrigin::Catalog(entry) => entry.description,
            ProgramOrigin::LocalFile { .. } => {
                "Executável/instalador local encontrado na pasta selecionada."
            }
        }
    }

    pub fn winget_id(&self) -> Option<&'static str> {
        match &self.origin {
            ProgramOrigin::Catalog(entry) => Some(entry.winget_id),
            ProgramOrigin::LocalFile { .. } => None,
        }
    }
}

/// Lista todos os executáveis (`.exe`/`.msi`) na pasta informada que não pertencem
/// a nenhum item já mapeado em `ESSENTIAL_PROGRAMS`.
pub fn list_unmatched_local_installers(dir: &Path) -> Vec<(String, String, PathBuf)> {
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return Vec::new();
    };

    let matched_paths: std::collections::HashSet<PathBuf> = ESSENTIAL_PROGRAMS
        .iter()
        .filter_map(|entry| find_local_installer(dir, entry))
        .collect();

    let mut extras = Vec::new();
    for item in read_dir.flatten() {
        let path = item.path();
        if !path.is_file() || matched_paths.contains(&path) {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_lowercase())
            .unwrap_or_default();
        if ext != "exe" && ext != "msi" {
            continue;
        }

        let file_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string();
        let display_name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&file_name)
            .to_string();
        extras.push((display_name, file_name, path));
    }

    extras.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
    extras
}

/// Carrega a lista de programas combinando o catálogo estático `ESSENTIAL_PROGRAMS`
/// com os executáveis locais adicionais encontrados em `local_dir`.
pub fn load_essential_programs(local_dir: &Path) -> Vec<ProgramItem> {
    let mut items: Vec<ProgramItem> = ESSENTIAL_PROGRAMS
        .iter()
        .map(|entry| ProgramItem {
            origin: ProgramOrigin::Catalog(entry),
            selected: false,
            state: ProgramInstallState::Idle,
        })
        .collect();

    for (name, file_name, path) in list_unmatched_local_installers(local_dir) {
        items.push(ProgramItem {
            origin: ProgramOrigin::LocalFile {
                name,
                file_name,
                path,
            },
            selected: false,
            state: ProgramInstallState::Idle,
        });
    }

    items
}

/// Atualiza a lista de programas preservando seleção e estado dos itens existentes
/// ao trocar ou recarregar a pasta de instaladores locais.
pub fn refresh_programs_with_local(programs: &mut Vec<ProgramItem>, local_dir: &Path) {
    let prev: std::collections::HashMap<String, (bool, ProgramInstallState)> = programs
        .drain(..)
        .map(|item| (item.id(), (item.selected, item.state)))
        .collect();

    let mut next = load_essential_programs(local_dir);
    for item in &mut next {
        if let Some((selected, state)) = prev.get(&item.id()) {
            item.selected = *selected;
            item.state = state.clone();
        }
    }
    *programs = next;
}

/// Eventos enviados pela thread de instalação em segundo plano para a interface.
#[derive(Debug, Clone)]
pub enum InstallProgressEvent {
    Started {
        item_id: String,
        name: String,
        index: usize,
        total: usize,
    },
    FallbackLocal {
        name: String,
        file_name: String,
    },
    FinishedItem {
        item_id: String,
        result: Result<InstallSource, String>,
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

/// Pasta padrão de instaladores locais (`.\instaladores` ao lado do executável).
pub fn default_local_installers_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            return parent.join("instaladores");
        }
    }
    PathBuf::from("instaladores")
}

fn installers_config_candidates() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            paths.push(parent.join("iryon-installers.cfg"));
        }
    }
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        paths.push(
            PathBuf::from(local_app_data)
                .join("IryonSetup")
                .join("installers_dir.txt"),
        );
    }
    paths
}

/// Carrega o caminho salvo da pasta de instaladores locais ou retorna o padrão `.\instaladores`.
pub fn load_local_installers_dir() -> PathBuf {
    for cfg in installers_config_candidates() {
        if let Ok(content) = std::fs::read_to_string(&cfg) {
            let trimmed = content.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed);
            }
        }
    }
    default_local_installers_dir()
}

/// Persiste o caminho da pasta de instaladores locais escolhida pelo usuário.
pub fn save_local_installers_dir(path: &Path) -> Result<(), String> {
    let text = path.to_string_lossy().trim().to_string();
    if text.is_empty() {
        return Err("O caminho da pasta não pode ficar vazio.".to_string());
    }

    let mut last_err = None;
    for cfg in installers_config_candidates() {
        if let Some(parent) = cfg.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::write(&cfg, &text) {
            Ok(()) => return Ok(()),
            Err(e) => last_err = Some(format!("{}: {e}", cfg.display())),
        }
    }

    Err(last_err.unwrap_or_else(|| "Não foi possível salvar a configuração da pasta.".to_string()))
}

/// Abre o seletor nativo de pastas do Windows (`SHBrowseForFolderW`).
#[cfg(windows)]
pub fn pick_installers_folder() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
    };
    use windows_sys::Win32::UI::Shell::{
        BIF_EDITBOX, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW, SHBrowseForFolderW,
        SHGetPathFromIDListW,
    };

    let title: Vec<u16> = "Selecionar pasta com instaladores (.exe / .msi)\0"
        .encode_utf16()
        .collect();

    unsafe {
        let com_hr = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);

        let mut bi: BROWSEINFOW = std::mem::zeroed();
        bi.lpszTitle = title.as_ptr();
        bi.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE | BIF_EDITBOX;

        let pidl = SHBrowseForFolderW(&mut bi);
        let result = if !pidl.is_null() {
            let mut buf = vec![0u16; 1024];
            let ok = SHGetPathFromIDListW(pidl, buf.as_mut_ptr());
            CoTaskMemFree(pidl as *const _);
            if ok != 0 {
                let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                Some(PathBuf::from(OsString::from_wide(&buf[..len])))
            } else {
                None
            }
        } else {
            None
        };

        if com_hr >= 0 {
            CoUninitialize();
        }
        result
    }
}

#[cfg(not(windows))]
pub fn pick_installers_folder() -> Option<PathBuf> {
    None
}

/// Procura na pasta informada um instalador `.exe` ou `.msi` compatível com o programa.
pub fn find_local_installer(dir: &Path, entry: &ProgramEntry) -> Option<PathBuf> {
    let read_dir = std::fs::read_dir(dir).ok()?;
    let winget_lower = entry.winget_id.to_lowercase();

    let mut exact_matches: Vec<PathBuf> = Vec::new();
    let mut msi_matches: Vec<PathBuf> = Vec::new();
    let mut exe_matches: Vec<PathBuf> = Vec::new();

    for item in read_dir.flatten() {
        let path = item.path();
        if !path.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_lowercase())
            .unwrap_or_default();
        if ext != "exe" && ext != "msi" {
            continue;
        }

        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
        let file_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.to_lowercase())
            .unwrap_or_default();

        if stem == winget_lower || file_name.contains(&winget_lower) {
            exact_matches.push(path);
        } else if entry
            .local_keywords
            .iter()
            .any(|kw| file_name.contains(kw))
        {
            if ext == "msi" {
                msi_matches.push(path);
            } else {
                exe_matches.push(path);
            }
        }
    }

    exact_matches.sort();
    msi_matches.sort();
    exe_matches.sort();

    exact_matches
        .into_iter()
        .chain(msi_matches)
        .chain(exe_matches)
        .next()
}

/// Instala um programa localmente a partir de um `.msi` ou `.exe` encontrado na pasta do usuário.
pub fn install_program_locally(path: &Path, entry: &ProgramEntry) -> Result<(), String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_default();

    let mut cmd = if ext == "msi" {
        let mut c = Command::new("msiexec.exe");
        c.arg("/i").arg(path).args(["/qn", "/norestart"]);
        c
    } else {
        let mut c = Command::new(path);
        if entry.winget_id == "Microsoft.Office" {
            if let Some(parent) = path.parent() {
                let cfg = parent.join("configuration.xml");
                if cfg.is_file() {
                    c.arg("/configure").arg(cfg);
                } else {
                    c.args(entry.silent_args);
                }
            } else {
                c.args(entry.silent_args);
            }
        } else {
            c.args(entry.silent_args);
        }
        c
    };

    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd
        .output()
        .map_err(|e| format!("Falha ao executar {}: {e}", path.display()))?;

    if output.status.success() {
        return Ok(());
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let detail = if stderr.is_empty() { stdout } else { stderr };

    Err(if detail.is_empty() {
        format!(
            "Instalador local {} retornou código {:?}",
            path.file_name().and_then(|s| s.to_str()).unwrap_or("executável"),
            output.status.code()
        )
    } else {
        detail
    })
}

/// Instala um executável local avulso (não pertencente ao catálogo fixo).
/// Arquivos `.msi` rodam silenciosamente via `msiexec`; `.exe` desconhecidos abrem normalmente.
pub fn install_standalone_local_file(path: &Path, file_name: &str) -> Result<(), String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_default();

    let mut cmd = if ext == "msi" {
        let mut c = Command::new("msiexec.exe");
        c.arg("/i").arg(path).args(["/qn", "/norestart"]);
        #[cfg(windows)]
        c.creation_flags(CREATE_NO_WINDOW);
        c
    } else {
        Command::new(path)
    };

    let output = cmd
        .output()
        .map_err(|e| format!("Falha ao executar {file_name}: {e}"))?;

    if output.status.success() {
        return Ok(());
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let detail = if stderr.is_empty() { stdout } else { stderr };

    Err(if detail.is_empty() {
        format!(
            "Instalador local {file_name} retornou código {:?}",
            output.status.code()
        )
    } else {
        detail
    })
}

/// Inicia a instalação em lote dos programas selecionados em uma thread separada,
/// usando `winget` como fonte primária para itens do catálogo e a pasta local como fallback,
/// além de instalar executáveis locais avulsos encontrados na pasta.
pub fn start_batch_install(
    targets: Vec<ProgramOrigin>,
    local_dir: Option<PathBuf>,
    winget_available: bool,
) -> Receiver<InstallProgressEvent> {
    let (tx, rx) = mpsc::channel();

    thread::spawn(move || {
        let total = targets.len();
        let mut success_count = 0usize;
        let mut error_count = 0usize;

        for (idx, origin) in targets.into_iter().enumerate() {
            let (item_id, name) = match &origin {
                ProgramOrigin::Catalog(entry) => (entry.winget_id.to_string(), entry.name.to_string()),
                ProgramOrigin::LocalFile { name, file_name, .. } => {
                    (format!("local:{}", file_name.to_lowercase()), name.clone())
                }
            };

            let _ = tx.send(InstallProgressEvent::Started {
                item_id: item_id.clone(),
                name: name.clone(),
                index: idx + 1,
                total,
            });

            let result = match origin {
                ProgramOrigin::Catalog(entry) => {
                    if winget_available {
                        match install_program_via_winget(entry.winget_id) {
                            Ok(()) => Ok(InstallSource::Winget),
                            Err(winget_err) => {
                                try_local_fallback(&tx, entry, local_dir.as_deref(), Some(winget_err))
                            }
                        }
                    } else {
                        try_local_fallback(&tx, entry, local_dir.as_deref(), None)
                    }
                }
                ProgramOrigin::LocalFile { file_name, path, .. } => {
                    match install_standalone_local_file(&path, &file_name) {
                        Ok(()) => Ok(InstallSource::Local(file_name)),
                        Err(err) => Err(err),
                    }
                }
            };

            if result.is_ok() {
                success_count += 1;
            } else {
                error_count += 1;
            }

            let _ = tx.send(InstallProgressEvent::FinishedItem { item_id, result });
        }

        let _ = tx.send(InstallProgressEvent::CompletedAll {
            success_count,
            error_count,
        });
    });

    rx
}

fn try_local_fallback(
    tx: &mpsc::Sender<InstallProgressEvent>,
    entry: &'static ProgramEntry,
    local_dir: Option<&Path>,
    winget_err: Option<String>,
) -> Result<InstallSource, String> {
    let Some(dir) = local_dir else {
        return Err(winget_err.unwrap_or_else(|| {
            "Winget indisponível e nenhuma pasta local configurada.".to_string()
        }));
    };

    if let Some(installer_path) = find_local_installer(dir, entry) {
        let file_name = installer_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("instalador")
            .to_string();

        let _ = tx.send(InstallProgressEvent::FallbackLocal {
            name: entry.name.to_string(),
            file_name: file_name.clone(),
        });

        match install_program_locally(&installer_path, entry) {
            Ok(()) => Ok(InstallSource::Local(file_name)),
            Err(local_err) => match winget_err {
                Some(w) => Err(format!("Winget: {w}\nFallback local ({file_name}): {local_err}")),
                None => Err(format!("Falha no instalador local ({file_name}): {local_err}")),
            },
        }
    } else {
        match winget_err {
            Some(w) => Err(format!(
                "Winget: {w}\nNenhum instalador local encontrado em {}.",
                dir.display()
            )),
            None => Err(format!(
                "Winget indisponível e nenhum instalador local encontrado em {}.",
                dir.display()
            )),
        }
    }
}
