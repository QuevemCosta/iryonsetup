//! Helpers diretos para leitura e escrita no Registro do Windows (`HKLM` e `HKCU`).
//!
//! Fornece funções simples e seguras para manipular valores `REG_DWORD`,
//! `REG_BINARY` e verificar a existência de chaves/valores sem expor
//! complexidade da API `winreg` para o restante do projeto.

use std::io;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE};
use winreg::{RegKey, RegValue};

/// Raiz do Registro suportada pelas otimizações.
#[derive(Debug, Clone, Copy)]
pub enum RegRoot {
    /// `HKEY_LOCAL_MACHINE` (configurações globais da máquina).
    Hklm,
    /// `HKEY_CURRENT_USER` (configurações do usuário atual).
    Hkcu,
}

impl RegRoot {
    fn open_predef(self) -> RegKey {
        match self {
            RegRoot::Hklm => RegKey::predef(HKEY_LOCAL_MACHINE),
            RegRoot::Hkcu => RegKey::predef(HKEY_CURRENT_USER),
        }
    }
}

/// Lê um valor `REG_DWORD` (`u32`) do Registro.
/// Retorna `None` se a chave ou o valor não existir.
pub fn read_dword(root: RegRoot, subkey: &str, value_name: &str) -> Option<u32> {
    let key = root.open_predef().open_subkey_with_flags(subkey, KEY_READ).ok()?;
    key.get_value::<u32, _>(value_name).ok()
}

/// Escreve um valor `REG_DWORD` (`u32`) no Registro, criando a subchave se necessário.
pub fn write_dword(root: RegRoot, subkey: &str, value_name: &str, value: u32) -> io::Result<()> {
    let (key, _) = root.open_predef().create_subkey_with_flags(subkey, KEY_WRITE)?;
    key.set_value(value_name, &value)
}

/// Remove um valor específico do Registro. Ignora erro caso a chave ou valor não exista.
pub fn delete_value_if_exists(root: RegRoot, subkey: &str, value_name: &str) -> io::Result<()> {
    match root.open_predef().open_subkey_with_flags(subkey, KEY_WRITE) {
        Ok(key) => match key.delete_value(value_name) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Lê um valor `REG_SZ` (`String`) do Registro.
/// Retorna `None` se a chave ou o valor não existir.
pub fn read_string(root: RegRoot, subkey: &str, value_name: &str) -> Option<String> {
    let key = root.open_predef().open_subkey_with_flags(subkey, KEY_READ).ok()?;
    key.get_value::<String, _>(value_name).ok()
}

/// Escreve um valor `REG_SZ` (`&str`) no Registro, criando a subchave se necessário.
pub fn write_string(root: RegRoot, subkey: &str, value_name: &str, value: &str) -> io::Result<()> {
    let (key, _) = root.open_predef().create_subkey_with_flags(subkey, KEY_WRITE)?;
    key.set_value(value_name, &value)
}

/// Lê um valor `REG_BINARY` (`Vec<u8>`) do Registro.
pub fn read_binary(root: RegRoot, subkey: &str, value_name: &str) -> Option<Vec<u8>> {
    let key = root.open_predef().open_subkey_with_flags(subkey, KEY_READ).ok()?;
    let raw = key.get_raw_value(value_name).ok()?;
    Some(raw.bytes)
}

/// Escreve um valor `REG_BINARY` no Registro, criando a subchave se necessário.
pub fn write_binary(
    root: RegRoot,
    subkey: &str,
    value_name: &str,
    bytes: &[u8],
) -> io::Result<()> {
    let (key, _) = root.open_predef().create_subkey_with_flags(subkey, KEY_WRITE)?;
    let reg_val = RegValue {
        bytes: bytes.to_vec(),
        vtype: winreg::enums::REG_BINARY,
    };
    key.set_raw_value(value_name, &reg_val)
}

/// Lista todos os pares `(nome, valor_string)` de uma subchave do Registro.
pub fn list_string_values(root: RegRoot, subkey: &str) -> Vec<(String, String)> {
    let Ok(key) = root.open_predef().open_subkey_with_flags(subkey, KEY_READ) else {
        return Vec::new();
    };

    key.enum_values()
        .filter_map(|res| {
            let (name, val) = res.ok()?;
            let text = String::from_utf8_lossy(&val.bytes)
                .trim_end_matches('\0')
                .to_string();
            // RegValue string no Windows é UTF-16LE quando lido cru; usa get_value para precisão
            let parsed = key.get_value::<String, _>(&name).unwrap_or(text);
            Some((name, parsed))
        })
        .collect()
}
