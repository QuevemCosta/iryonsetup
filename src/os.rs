//! Módulo de detecção do Sistema Operacional e guarda de plataforma.
//!
//! Utiliza a API nativa `RtlGetVersion` (ntdll.dll) no Windows para obter a
//! versão real e o número de build sem sofrer interferência de shims de
//! compatibilidade, diferenciando com precisão Windows 10, Windows 11,
//! versões antigas (7/8) e Windows Server.

/// Versões de sistema operacional suportadas pelo Iryon Setup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsVersion {
    /// Windows 10 (Build 10240 até 21999, edição Workstation).
    Windows10 { build: u32 },
    /// Windows 11 (Build 22000 ou superior, edição Workstation).
    Windows11 { build: u32 },
}

impl WindowsVersion {
    /// Retorna o nome amigável da versão detectada para exibição na interface.
    pub fn display_name(&self) -> String {
        match self {
            WindowsVersion::Windows10 { build } => format!("Windows 10 (Build {build})"),
            WindowsVersion::Windows11 { build } => format!("Windows 11 (Build {build})"),
        }
    }

    /// Indica se o sistema detectado é Windows 10.
    pub fn is_win10(&self) -> bool {
        matches!(self, WindowsVersion::Windows10 { .. })
    }

    /// Indica se o sistema detectado é Windows 11.
    pub fn is_win11(&self) -> bool {
        matches!(self, WindowsVersion::Windows11 { .. })
    }
}

/// Detecta a versão exata do Windows via `RtlGetVersion`.
///
/// Retorna `Ok(WindowsVersion)` caso o ambiente seja Windows 10 ou Windows 11
/// (Workstation). Caso contrário, retorna `Err(mensagem)` descrevendo a
/// incompatibilidade.
#[cfg(windows)]
pub fn detect_supported_os() -> Result<WindowsVersion, String> {
    use std::mem::size_of;
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOEXW;

    const VER_NT_WORKSTATION: u8 = 1;

    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(lpVersionInformation: *mut OSVERSIONINFOEXW) -> i32;
    }

    let mut info: OSVERSIONINFOEXW = unsafe { std::mem::zeroed() };
    info.dwOSVersionInfoSize = size_of::<OSVERSIONINFOEXW>() as u32;

    let status = unsafe { RtlGetVersion(&mut info) };
    if status != 0 {
        return Err(format!(
            "Não foi possível consultar a versão do Windows (NTSTATUS: 0x{status:08X})."
        ));
    }

    // Bloqueia Windows Server / Domain Controller
    if info.wProductType != VER_NT_WORKSTATION {
        return Err(format!(
            "Sistema incompatível: Windows Server detectado (Major {}, Build {}).\n\
             O Iryon Setup suporta apenas Windows 10 e Windows 11 Desktop.",
            info.dwMajorVersion, info.dwBuildNumber
        ));
    }

    // Windows 10 e Windows 11 compartilham dwMajorVersion == 10
    if info.dwMajorVersion == 10 && info.dwBuildNumber >= 22000 {
        Ok(WindowsVersion::Windows11 {
            build: info.dwBuildNumber,
        })
    } else if info.dwMajorVersion == 10 && info.dwBuildNumber >= 10240 {
        Ok(WindowsVersion::Windows10 {
            build: info.dwBuildNumber,
        })
    } else {
        Err(format!(
            "Sistema incompatível: Windows {}.{} (Build {}).\n\
             O Iryon Setup requer Windows 10 (Build 10240+) ou Windows 11.",
            info.dwMajorVersion, info.dwMinorVersion, info.dwBuildNumber
        ))
    }
}

/// Fallback para compilação/execução em sistemas não-Windows (Linux/macOS).
#[cfg(not(windows))]
pub fn detect_supported_os() -> Result<WindowsVersion, String> {
    Err(format!(
        "Plataforma incompatível ({}).\n\
         O Iryon Setup foi projetado exclusivamente para Windows 10 e Windows 11.",
        std::env::consts::OS
    ))
}

/// Exibe um diálogo nativo de erro informando a incompatibilidade de plataforma.
#[cfg(windows)]
pub fn show_fatal_error_dialog(title: &str, message: &str) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    let title_w = to_wide(title);
    let msg_w = to_wide(message);

    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            msg_w.as_ptr(),
            title_w.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[cfg(not(windows))]
pub fn show_fatal_error_dialog(title: &str, message: &str) {
    eprintln!("[{title}] {message}");
}
