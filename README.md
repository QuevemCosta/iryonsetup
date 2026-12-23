# Iryon Setup

Utilitário nativo, ultraleve e portátil em **Rust** com interface de terminal interativa (**TUI** via `ratatui` + `crossterm`) para otimização pós-instalação do **Windows 10** e **Windows 11**, gerenciamento de inicialização, personalização de informações OEM e instalação silenciosa de programas essenciais.

---

## Por que TUI (sem Interface Gráfica)?

Originalmente o projeto utilizava uma interface gráfica (`eframe`/`egui`), porém sistemas recém-formatados e máquinas virtuais frequentemente enfrentavam problemas de compatibilidade por falta de dependências externas (`VCRUNTIME140.dll`), drivers de vídeo, OpenGL, Vulkan ou aceleração 3D (DirectX 12).

Como o propósito do **Iryon Setup** é consumir o **mínimo possível de recursos** e executar com confiabilidade exatamente aquilo para o que foi desenvolvido, a interface gráfica foi removida em favor de uma **TUI nativa**:
- **Compatibilidade universal:** roda em qualquer Windows 10/11 recém-instalado, VMs (VirtualBox, VMware, Hyper-V) sem aceleração 3D, Modo de Segurança e sessões remotas — sem exigir GPU, drivers gráficos ou pacotes redistribuíveis.
- **Zero dependências externas:** runtime C estático (`+crt-static` em `.cargo/config.toml`) e apenas DLLs básicas do próprio Windows (`ntdll`, `kernel32`, `advapi32`, `user32`, `comdlg32`).
- **Leve e portátil:** executável único com cerca de **1 MB**.
- **Interação completa:** suporte a **mouse** (cliques em abas, listas, campos, botões e scroll) e **atalhos de teclado**, além de **barras de progresso em tempo real** para todas as operações em segundo plano.

---

## Download (Última Release)

- **Download direto do executável portátil:** [Baixar iryon-setup.exe (Última Release)](https://github.com/QuevemCosta/iryonsetup/releases/latest/download/iryon-setup.exe)
- **Página de releases:** [github.com/QuevemCosta/iryonsetup/releases/latest](https://github.com/QuevemCosta/iryonsetup/releases/latest)

> Basta baixar e executar o `iryon-setup.exe`. Ele solicitará permissão de Administrador via UAC e abrirá a interface interativa no console do Windows.

---

## Requisitos de Sistema

- **Sistema Operacional:** Windows 10 (Build `10240` ou superior) ou Windows 11 (Build `22000` ou superior), edição Desktop (`Workstation`).
  - *Sistemas incompatíveis (Linux, macOS, Windows 7/8 ou Windows Server) são bloqueados na inicialização com um diálogo de erro.*
- **Privilégios:** Execução como **Administrador** (solicitada automaticamente via UAC pelo manifesto embutido no executável).
- **Para instalação de programas:** `winget.exe` (*Instalador de Aplicativo* da Microsoft Store). Caso não esteja instalado, o próprio aplicativo oferece a opção **[W] Instalar Winget** para baixar e registrar automaticamente o pacote oficial e suas dependências (`VCLibs` e `UI.Xaml`).

---

## Estrutura do Projeto

```text
iryonsetup/
├── .cargo/
│   └── config.toml             # Linkagem estática do CRT (+crt-static) para portabilidade
├── Cargo.toml                  # Dependências (ratatui, crossterm, winreg, image, windows-sys)
├── build.rs                    # Embute ícone (.ico) e manifesto UAC (requireAdministrator)
├── assets/
│   ├── icon.ico                # Ícone multi-resolução (16, 32, 48, 256) do executável
│   └── icon.png                # Ícone 256×256 de referência
└── src/
    ├── main.rs                 # Guarda de SO e inicialização da TUI
    ├── os.rs                   # Detecção exata via RtlGetVersion (ntdll) e MessageBoxW
    ├── tui.rs                  # Interface TUI (teclado/mouse, temas Claro/Escuro, abas, progresso e modais)
    ├── optimizations.rs        # Leitura bidirecional, execução assíncrona e aplicação via Registro/SPI
    ├── startup.rs              # Gerenciamento não destrutivo de aplicativos de inicialização (StartupApproved)
    ├── oem.rs                  # Edição de OEMInformation, formatação de telefone e BMP 24-bit 120×120
    ├── programs.rs             # Catálogo, fila assíncrona via winget, fallback/descoberta local e instalador do winget
    └── system/
        ├── mod.rs              # Módulo de acesso ao sistema
        ├── registry.rs         # Helpers diretos para HKLM/HKCU (DWORD, SZ, BINARY)
        └── powershell.rs       # Execução silenciosa (CREATE_NO_WINDOW) de PowerShell e sc.exe
```

---

## Compilação e Execução (Desenvolvimento)

### Gerar executável portátil (Release)

Em um ambiente com Rust e Visual Studio Build Tools (`x64` MSVC):

```powershell
cargo build --release
```

O binário final será gerado em `target\release\iryon-setup.exe`.

### Como executar

- **Pelo Explorador de Arquivos:** dê um duplo clique em `iryon-setup.exe` e aceite o prompt de Administrador (UAC).
- **Pelo PowerShell:**
  ```powershell
  Start-Process .\target\release\iryon-setup.exe -Verb RunAs
  ```
- **Pelo `cargo run`:** abra o terminal **como Administrador** e execute `cargo run`.

---

## Modo de Uso

Ao abrir o aplicativo, o **Iryon Setup** identifica automaticamente a versão do Windows no cabeçalho e exibe apenas as opções compatíveis com o sistema detectado.

- **Navegação global:**
  - **Abas:** teclas `1`–`4`, `←`/`→`, `Tab` ou clique do mouse na aba desejada.
  - **Listas e campos:** `↑`/`↓`, `PgUp`/`PgDn`, scroll do mouse ou clique direto.
  - **Tema Claro / Escuro:** pressione `T` ou clique no botão **Tema** no cabeçalho (preferência salva em `HKCU\Software\IryonSetup`).
  - **Sair:** `Q` ou `Esc`.
- **Barras de progresso e feedback:** operações demoradas (otimizações, instalação de programas, instalação do `winget`, salvamento OEM, inicialização e reinício do Explorer) rodam em segundo plano com barra de progresso em tempo real e exibem um modal centralizado ao concluir, com sugestão de solução em caso de erro.

### 1. Aba `[1] Otimizações`

Realiza uma **leitura bidirecional** do Registro e dos pacotes instalados antes de exibir as opções:
- **`[x]` ao abrir:** a otimização já está ativa no sistema.
- **Indicador `*`:** alteração pendente (ainda não aplicada).
- **Painel lateral de detalhes:** exibe a descrição amigável e o detalhe técnico do item selecionado.
- **Atalhos:** `[L]` Perfil Leve (marca tudo), `[D]` Desmarcar Tudo, `[Espaço]` alternar item, `[A]` / `[Enter]` Aplicar Alterações, `[R]` Recarregar e `[E]` Reiniciar Explorer (quando necessário).

#### Otimizações disponíveis

- **Comuns (Windows 10 e 11):**
  - *Desativar Telemetria e Diagnóstico:* define `AllowTelemetry = 0` e desativa o serviço `DiagTrack`.
  - *Desabilitar Efeitos de Transparência:* define `EnableTransparency = 0`.
  - *Otimizar Efeitos Visuais (Desempenho):* configura `VisualFXSetting = 3`, `UserPreferencesMask`, chaves DWM/Desktop e aplica imediatamente via `SystemParametersInfoW`, mantendo apenas combo box deslizante, miniaturas (`IconsOnly = 0`) e fontes suavizadas (`FontSmoothing = "2"`).
  - *Ocultar Pesquisa da Barra de Tarefas:* define `SearchboxTaskbarMode = 0` em `HKCU\Software\Microsoft\Windows\CurrentVersion\Search`.
- **Exclusivas do Windows 10:**
  - *Remover Bloatware Nativo (Appx):* desinstala Xbox, Clima, Notícias, Dicas, 3D Viewer e apps relacionados.
  - *Desativar Notícias e Interesses:* oculta o feed da barra de tarefas (`ShellFeedsTaskbarViewMode = 2` e `EnableFeeds = 0`).
  - *Desativar Cortana:* bloqueia a Cortana via política (`AllowCortana = 0`).
- **Exclusivas do Windows 11:**
  - *Desativar Widgets:* oculta o painel de Widgets (`TaskbarDa = 0`).
  - *Desativar Copilot:* desabilita o Windows Copilot (`TurnOffWindowsCopilot = 1`).
  - *Desativar e Remover Teams (Chat):* oculta o ícone da barra (`TaskbarMn = 0`) e remove pacotes `MicrosoftTeams*`.
  - *Desinstalar Apps Nativos Pesados:* remove Vincular ao Celular, Cortana, Clipchamp, Xbox, Clima, Notícias, DevHome e Copilot.

---

### 2. Aba `[2] Inicialização`

Gerencia aplicativos configurados para iniciar com o Windows (`HKCU` / `HKLM` / `WOW6432Node`) através de `StartupApproved`, o mesmo mecanismo não destrutivo do Gerenciador de Tarefas.
- **`[Espaço]` ou clique:** alterna entre `[ATIVO]` e `[DESATIVADO]`.
- **`[A]` / `[Enter]`:** salva as alterações no Registro.
- **`[R]`:** recarrega a lista.

---

### 3. Aba `[3] Informações OEM`

Permite personalizar os dados de fabricante e suporte exibidos nas propriedades do sistema do Windows (`HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\OEMInformation`) em um formulário organizado em **duas colunas** (3 linhas × 2 colunas):
- **Fabricante (Manufacturer)** | **Modelo (Model)**
- **Telefone de Suporte** *(formatado automaticamente para `(00) 0 0000-0000`)* | **Horário de Suporte**
- **Site / URL de Suporte** | **Logo OEM**

**Fluxo de uso:**
1. Clique em qualquer campo (ou navegue com `↑`/`↓` e pressione `Enter`) para editar. `Tab` avança para o próximo campo.
2. Para o logotipo, pressione `Enter` no campo **Logo OEM** ou `[L]` para abrir o seletor de arquivos e escolher `.png`, `.jpg`, `.jpeg` ou `.bmp` (ou `[E]` para digitar o caminho manualmente). Ao salvar, imagens PNG/JPG são convertidas automaticamente para **BMP 24-bit 120×120 pixels** em `C:\Windows\System32\oemlogo.bmp`.
3. Use `[P]` para preencher o **Padrão Iryon**, `[S]` para **Salvar OEM**, `[X]` para **Limpar OEM** do Registro e `[R]` para **Recarregar**.

---

### 4. Aba `[4] Programas`

Permite instalar aplicativos de terceiros silenciosamente via `winget` com **fallback automático para instaladores locais** (`.exe`/`.msi`) sem travar a interface. Caso o `winget` não esteja disponível no sistema, a opção **[W] Instalar Winget** realiza o download e registro automático do *App Installer* com suas dependências — ou você pode instalar diretamente a partir da pasta local.

**Catálogo padrão:**
- **Navegadores:** Mozilla Firefox, Google Chrome, Vivaldi.
- **Utilitários e Produtividade:** Pacote Office (Microsoft 365), PDFgear, WinRAR.

**Pasta de instaladores locais (Fallback & Executáveis Avulsos):**
- **Pasta padrão:** `.\instaladores` ao lado do executável `iryon-setup.exe` (caminho salvo automaticamente em `iryon-installers.cfg` ou `%LOCALAPPDATA%\IryonSetup\installers_dir.txt`).
- **Configuração da pasta:** pressione **`[P]` Pasta Local** para escolher pelo seletor gráfico do Windows ou **`[E]` Editar Caminho** (ou clique na caixa da pasta) para digitar/colar o caminho manualmente. Pressione **`[R]`** para atualizar a listagem.
- **Listagem inteligente:**
  - Itens do catálogo que possuem instalador compatível na pasta exibem o indicador `[Local disponível]`.
  - Outros arquivos `.exe` ou `.msi` colocados na pasta aparecem automaticamente na lista com a tag `[Local]`, podendo ser selecionados e instalados normalmente.
- **Fallback automático:** se o `winget` falhar ou não estiver instalado, o aplicativo busca e executa automaticamente o instalador correspondente na pasta configurada (`.msi` via `msiexec /i ... /qn /norestart` e `.exe` com as flags silenciosas configuradas).

**Fluxo de uso:**
1. (Opcional) Coloque seus instaladores `.exe`/`.msi` na pasta padrão `.\instaladores` ou selecione outra pasta com `[P]` / `[E]`.
2. Marque os programas desejados com `Espaço`/clique (ou `[A]` Sel. Todos / `[D]` Limpar).
3. Pressione `[I]` ou `Enter` para iniciar a instalação em lote e acompanhe a barra de progresso.

---

## Como Expandir o Projeto

### Adicionar uma nova otimização
1. Adicione uma variante ao enum `OptimizationId` em [src/optimizations.rs](src/optimizations.rs).
2. Inclua o item em `load_optimizations_for_os()`, adicione a descrição amigável em `friendly_description()` ([src/tui.rs](src/tui.rs)) e implemente `is_applied()` e `set_applied()`.

### Adicionar um novo programa (`winget`)
1. Consulte o ID exato com `winget search <nome>`.
2. Adicione uma nova entrada `ProgramEntry` na constante `ESSENTIAL_PROGRAMS` em [src/programs.rs](src/programs.rs), informando também `local_keywords` e `silent_args` para o fallback local. A TUI exibirá o item automaticamente na lista.
