//! Camada de acesso ao sistema operacional (Registro do Windows e PowerShell).
//!
//! Toda interação direta com chaves HKLM/HKCU, serviços e pacotes Appx fica
//! isolada aqui, mantendo a interface gráfica desacoplada da lógica de baixo nível.

pub mod powershell;
pub mod registry;
