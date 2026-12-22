//! Wrapper minimalista para execução de comandos PowerShell e `sc.exe`
//! sem abrir janelas de console piscando na tela (`CREATE_NO_WINDOW`).

use std::io;
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

/// Flag Win32 `CREATE_NO_WINDOW` para ocultar o console durante comandos em lote.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Executa um script PowerShell de forma silenciosa e retorna `Ok(stdout)` ou `Err(stderr)`.
pub fn run_powershell(script: &str) -> Result<String, String> {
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

    let output = cmd
        .output()
        .map_err(|e| format!("Falha ao iniciar powershell.exe: {e}"))?;

    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Err(if stderr.is_empty() { stdout } else { stderr })
    }
}

/// Verifica se ao menos um pacote Appx correspondente a qualquer padrão da lista está instalado.
pub fn is_any_appx_installed(patterns: &[&str]) -> bool {
    if patterns.is_empty() {
        return false;
    }

    let checks: Vec<String> = patterns
        .iter()
        .map(|p| format!("(Get-AppxPackage -Name '{p}' -ErrorAction SilentlyContinue)"))
        .collect();

    let script = format!(
        "$found = @({}); if ($found.Count -gt 0) {{ 'YES' }} else {{ 'NO' }}",
        checks.join(" + ")
    );

    matches!(run_powershell(&script), Ok(out) if out.contains("YES"))
}

/// Remove pacotes Appx (para o usuário atual e provisionados) com base nos padrões informados.
///
/// Nota: Pacotes Appx removidos não são reinstalados automaticamente ao desmarcar o checkbox;
/// caso deseje restaurá-los futuramente, é possível via Microsoft Store ou `winget`.
pub fn remove_appx_packages(patterns: &[&str]) -> Result<(), String> {
    if patterns.is_empty() {
        return Ok(());
    }

    let mut commands = Vec::with_capacity(patterns.len());
    for pattern in patterns {
        commands.push(format!(
            "Get-AppxPackage -AllUsers -Name '{pattern}' -ErrorAction SilentlyContinue | Remove-AppxPackage -AllUsers -ErrorAction SilentlyContinue; \
             Get-AppxProvisionedPackage -Online -ErrorAction SilentlyContinue | Where-Object {{ $_.DisplayName -like '{pattern}' }} | Remove-AppxProvisionedPackage -Online -ErrorAction SilentlyContinue"
        ));
    }

    run_powershell(&commands.join("; ")).map(|_| ())
}

/// Configura o tipo de inicialização e o estado atual de um serviço do Windows via `sc.exe`.
///
/// `disable = true` -> `sc config <service> start= disabled` + `sc stop <service>`
/// `disable = false` -> `sc config <service> start= auto` + `sc start <service>`
pub fn set_service_disabled(service_name: &str, disable: bool) -> io::Result<()> {
    let start_mode = if disable { "disabled" } else { "auto" };

    let mut cfg = Command::new("sc.exe");
    cfg.args(["config", service_name, "start=", start_mode]);
    #[cfg(windows)]
    cfg.creation_flags(CREATE_NO_WINDOW);
    let _ = cfg.output()?;

    let action = if disable { "stop" } else { "start" };
    let mut act = Command::new("sc.exe");
    act.args([action, service_name]);
    #[cfg(windows)]
    act.creation_flags(CREATE_NO_WINDOW);
    let _ = act.output();

    Ok(())
}
