/// Script de build responsável por embutir o ícone (`assets/icon.ico`) e o
/// manifesto de aplicativo do Windows (`requireAdministrator`) em um único
/// recurso Win32 no executável final.
fn main() {
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set_manifest(
            r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="requireAdministrator" uiAccess="false" />
      </requestedPrivileges>
    </security>
  </trustInfo>
</assembly>"#,
        );

        if let Err(e) = res.compile() {
            println!("cargo:warning=Falha ao compilar recursos Windows (ícone/manifesto): {e}");
        }
    }

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon.ico");
}
