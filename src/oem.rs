//! Gerenciamento das informações de fabricante/suporte (`OEMInformation`)
//! exibidas nas propriedades do sistema do Windows, além da conversão
//! automática de imagens PNG/JPG para o formato `oemlogo.bmp` exigido pelo Windows.
//!
//! Chave manipulada:
//! `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\OEMInformation`

use std::path::{Path, PathBuf};

use image::imageops::{overlay, FilterType};
use image::{DynamicImage, ImageFormat, RgbImage, RgbaImage};

use crate::system::registry::{delete_value_if_exists, read_string, write_string, RegRoot};

/// Subchave do Registro para informações OEM do Windows.
const OEM_SUBKEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\OEMInformation";

/// Caminho padrão onde o Windows espera o logotipo OEM em formato BMP.
pub const DEFAULT_OEM_LOGO_PATH: &str = r"C:\Windows\System32\oemlogo.bmp";

/// Dimensão máxima (largura e altura em pixels) recomendada pelo Windows para `oemlogo.bmp`.
const OEM_LOGO_SIZE: u32 = 120;

/// Dados editáveis da chave `OEMInformation`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OemInfo {
    pub manufacturer: String,
    pub model: String,
    pub support_phone: String,
    pub support_hours: String,
    pub support_url: String,
    pub logo: String,
}

impl Default for OemInfo {
    /// Valores padrão sugeridos para personalização pós-formatação Iryon Setup.
    fn default() -> Self {
        Self {
            manufacturer: "Iryon Tecnologia".to_string(),
            model: "PC Otimizado - Iryon Setup".to_string(),
            support_phone: "(93) 9 9999-9999".to_string(),
            support_hours: "Segunda a Sexta, 08:00 às 18:00".to_string(),
            support_url: "https://seusite.com.br".to_string(),
            logo: DEFAULT_OEM_LOGO_PATH.to_string(),
        }
    }
}

/// Formata um telefone brasileiro para `(00) 0 0000-0000` (11 dígitos)
/// ou `(00) 0000-0000` (10 dígitos).
pub fn format_br_phone(raw: &str) -> String {
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    match digits.len() {
        11 => format!(
            "({}) {} {}-{}",
            &digits[0..2],
            &digits[2..3],
            &digits[3..7],
            &digits[7..11]
        ),
        10 => format!("({}) {}-{}", &digits[0..2], &digits[2..6], &digits[6..10]),
        0 => String::new(),
        _ => raw.trim().to_string(),
    }
}

impl OemInfo {
    /// Lê os valores atualmente gravados em `HKLM\...\OEMInformation`.
    /// Campos ausentes no Registro são carregados como string vazia.
    pub fn load_from_registry() -> Self {
        Self {
            manufacturer: read_string(RegRoot::Hklm, OEM_SUBKEY, "Manufacturer").unwrap_or_default(),
            model: read_string(RegRoot::Hklm, OEM_SUBKEY, "Model").unwrap_or_default(),
            support_phone: read_string(RegRoot::Hklm, OEM_SUBKEY, "SupportPhone").unwrap_or_default(),
            support_hours: read_string(RegRoot::Hklm, OEM_SUBKEY, "SupportHours").unwrap_or_default(),
            support_url: read_string(RegRoot::Hklm, OEM_SUBKEY, "SupportURL").unwrap_or_default(),
            logo: read_string(RegRoot::Hklm, OEM_SUBKEY, "Logo").unwrap_or_default(),
        }
    }

    /// Grava cada campo preenchido no Registro (`REG_SZ`).
    /// Campos deixados em branco são removidos do Registro.
    pub fn save_to_registry(&self) -> Result<(), String> {
        let fields = [
            ("Manufacturer", self.manufacturer.trim()),
            ("Model", self.model.trim()),
            ("SupportPhone", self.support_phone.trim()),
            ("SupportHours", self.support_hours.trim()),
            ("SupportURL", self.support_url.trim()),
            ("Logo", self.logo.trim()),
        ];

        for (name, value) in fields {
            if value.is_empty() {
                delete_value_if_exists(RegRoot::Hklm, OEM_SUBKEY, name)
                    .map_err(|e| format!("Erro ao remover '{name}': {e}"))?;
            } else {
                write_string(RegRoot::Hklm, OEM_SUBKEY, name, value)
                    .map_err(|e| format!("Erro ao gravar '{name}': {e}"))?;
            }
        }

        Ok(())
    }

    /// Remove todos os valores OEM do Registro e limpa os campos em memória.
    pub fn clear_from_registry(&mut self) -> Result<(), String> {
        *self = Self {
            manufacturer: String::new(),
            model: String::new(),
            support_phone: String::new(),
            support_hours: String::new(),
            support_url: String::new(),
            logo: String::new(),
        };
        self.save_to_registry()
    }
}

/// Converte uma imagem PNG, JPG ou BMP para um arquivo `.bmp` 120×120 pixels
/// (proporção preservada e centralizada) e grava em `C:\Windows\System32\oemlogo.bmp`.
///
/// Retorna o caminho final salvo (`DEFAULT_OEM_LOGO_PATH`) em caso de sucesso.
pub fn convert_and_install_logo(source_path: &Path) -> Result<String, String> {
    let img = image::open(source_path)
        .map_err(|e| format!("Não foi possível abrir a imagem selecionada: {e}"))?;

    // Redimensiona mantendo a proporção para caber em 120x120
    let resized = img.resize(OEM_LOGO_SIZE, OEM_LOGO_SIZE, FilterType::Lanczos3);
    let rgba = resized.to_rgba8();

    // Centraliza em um canvas exato de 120x120 e converte para BMP 24-bit RGB
    // (formato exigido pelo Windows OEMInformation para exibir o logo corretamente).
    let mut canvas = RgbaImage::new(OEM_LOGO_SIZE, OEM_LOGO_SIZE);
    let offset_x = ((OEM_LOGO_SIZE - rgba.width()) / 2) as i64;
    let offset_y = ((OEM_LOGO_SIZE - rgba.height()) / 2) as i64;
    overlay(&mut canvas, &rgba, offset_x, offset_y);

    let mut rgb_canvas = RgbImage::new(OEM_LOGO_SIZE, OEM_LOGO_SIZE);
    for (x, y, px) in canvas.enumerate_pixels() {
        let a = px[3] as f32 / 255.0;
        let inv = 1.0 - a;
        // Fundo neutro escuro/cinza suave caso o PNG tenha transparência
        let r = (px[0] as f32 * a + 31.0 * inv) as u8;
        let g = (px[1] as f32 * a + 36.0 * inv) as u8;
        let b = (px[2] as f32 * a + 43.0 * inv) as u8;
        rgb_canvas.put_pixel(x, y, image::Rgb([r, g, b]));
    }

    let dest = Path::new(DEFAULT_OEM_LOGO_PATH);
    DynamicImage::ImageRgb8(rgb_canvas)
        .save_with_format(dest, ImageFormat::Bmp)
        .map_err(|e| format!("Falha ao salvar {DEFAULT_OEM_LOGO_PATH}: {e}"))?;

    Ok(DEFAULT_OEM_LOGO_PATH.to_string())
}

/// Abre o seletor nativo de arquivos do Windows (`GetOpenFileNameW`) filtrado para PNG, JPG e BMP.
#[cfg(windows)]
pub fn pick_logo_image_file() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::mem::size_of;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };

    // Filtro com terminação dupla em nulo exigida pela Win32 API
    let filter: Vec<u16> = "Imagens (*.png;*.jpg;*.jpeg;*.bmp)\0*.png;*.jpg;*.jpeg;*.bmp\0\0"
        .encode_utf16()
        .collect();
    let title: Vec<u16> = "Selecionar Logo OEM (PNG / JPG / BMP)\0"
        .encode_utf16()
        .collect();

    let mut file_buf = vec![0u16; 1024];

    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if ok == 0 {
        return None;
    }

    let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
    let path_str = OsString::from_wide(&file_buf[..len]);
    Some(PathBuf::from(path_str))
}

#[cfg(not(windows))]
pub fn pick_logo_image_file() -> Option<PathBuf> {
    None
}
