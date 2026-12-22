# Iryon Setup

Utilitário desktop nativo, leve e portátil escrito em **Rust** (`eframe`/`egui`) para otimização pós-instalação do **Windows 10** e **Windows 11**, personalização de informações OEM e instalação silenciosa de programas essenciais.

---

## Download (Última Release)

- **Download direto do executável portátil:** [Baixar iryon-setup.exe (Última Release)](https://github.com/QuevemCosta/iryonsetup/releases/latest/download/iryon-setup.exe)
- **Página de releases:** [github.com/QuevemCosta/iryonsetup/releases/latest](https://github.com/QuevemCosta/iryonsetup/releases/latest)

> Basta baixar e executar o `iryon-setup.exe` (ele solicitará permissão de Administrador via UAC e abrirá diretamente a interface gráfica, sem janela de terminal).

---

## Requisitos de Sistema

- **Sistema Operacional:** Windows 10 (Build `10240` ou superior) ou Windows 11 (Build `22000` ou superior), edição Desktop (`Workstation`).
  - *Sistemas incompatíveis (Linux, macOS, Windows 7/8 ou Windows Server) são bloqueados na inicialização com um diálogo de erro.*
- **Privilégios:** Execução como **Administrador** (solicitada automaticamente via UAC pelo manifesto embutido no executável).
- **Para instalação de programas:** `winget.exe` (*Instalador de Aplicativo* da Microsoft Store). Caso não esteja instalado, o próprio aplicativo oferece um botão **"Instalar Winget"** para instalá-lo automaticamente.

---

## Estrutura do Projeto

```text
iryonsetup/
├── Cargo.toml                  # Dependências e perfil de release otimizado para tamanho
├── build.rs                    # Embute ícone (.ico) e manifesto UAC (requireAdministrator)
├── assets/
│   ├── icon.ico                # Ícone multi-resolução (16, 32, 48, 256) do executável
│   └── icon.png                # Ícone 256×256 da janela/barra de tarefas
└── src/
    ├── main.rs                 # Guarda de SO, ocultação do console e inicialização da janela egui
    ├── os.rs                   # Detecção exata via RtlGetVersion (ntdll) e MessageBoxW
    ├── gui.rs                  # Interface gráfica (temas Claro/Escuro, abas, cards e modal de feedback)
    ├── optimizations.rs        # Leitura bidirecional e aplicação das otimizações
    ├── oem.rs                  # Edição de OEMInformation, formatação de telefone e BMP 24-bit 120×120
    ├── programs.rs             # Catálogo, fila assíncrona via winget e instalador do próprio winget
    ├── program_icons.rs        # Geração dos ícones 24×24 para os programas essenciais
    └── system/
        ├── mod.rs              # Módulo de acesso ao sistema
        ├── registry.rs         # Helpers diretos para HKLM/HKCU (DWORD, SZ, BINARY)
        └── powershell.rs       # Execução silenciosa (CREATE_NO_WINDOW) de PowerShell e sc.exe
```

---

## Compilação e Execução (Desenvolvimento)

### Gerar executável portátil (Release)

Em um ambiente com Rust e Visual Studio Build Tools (ou MinGW-w64):

```powershell
cargo build --release
```

O binário final será gerado em `target\release\iryon-setup.exe`.

### Como executar

- **Pelo Explorador de Arquivos:** dê um duplo clique em `iryon-setup.exe` e aceite o prompt de Administrador (UAC).
- **Pelo PowerShell (sem abrir terminal como Admin):**
  ```powershell
  Start-Process .\target\release\iryon-setup.exe -Verb RunAs
  ```
- **Pelo `cargo run`:** abra o terminal **como Administrador** e execute `cargo run`.

---

## Modo de Uso

Ao abrir o aplicativo, o **Iryon Setup** identifica automaticamente a versão do Windows no cabeçalho e exibe apenas as opções compatíveis com o sistema detectado.

- **Tema Claro / Tema Escuro:** use o botão no canto superior direito do cabeçalho para alternar entre os temas. A preferência é salva automaticamente no Registro (`HKCU\Software\IryonSetup`).
- **Feedback visual:** ao concluir ou falhar qualquer operação, um modal centralizado exibe o resultado e, em caso de erro, sugere uma possível solução.

### 1. Aba "Otimizações do Sistema"

A tela realiza uma **leitura bidirecional** do Registro e dos pacotes instalados antes de exibir as opções:
- **Checkbox marcado ao abrir:** a otimização já está ativa no sistema.
- **Indicador `*`:** indica alteração pendente (ainda não salva).
- **Atalhos rápidos:** use **Perfil Leve** para marcar todas as otimizações recomendadas ou **Desmarcar Tudo** para limpar a seleção.
- **Detalhes técnicos:** passe o mouse sobre o ícone **`(i)`** à direita de cada item para visualizar a chave de Registro ou comando correspondente.
- **Reversão:** desmarque uma opção já aplicada e salve para restaurar a configuração padrão *(exceto pacotes Appx já desinstalados)*.

**Fluxo de uso:**
1. Marque ou desmarque as otimizações desejadas.
2. Clique em **Salvar / Aplicar Alterações** no rodapé.
3. Caso alguma alteração visual ou da barra de tarefas exija recarregar a interface do Windows, o modal ou rodapé oferecerá o botão **Reiniciar Explorer**.
4. Use **Recarregar Estado** a qualquer momento para reler o Registro.

#### Otimizações disponíveis

- **Comuns (Windows 10 e 11):**
  - *Desativar Telemetria e Diagnóstico:* define `AllowTelemetry = 0` e desativa o serviço `DiagTrack`.
  - *Desabilitar Efeitos de Transparência:* define `EnableTransparency = 0`.
  - *Otimizar Efeitos Visuais (Desempenho):* configura `VisualFXSetting = 3` e `UserPreferencesMask`, mantendo apenas caixa de combinação deslizante, miniaturas (`IconsOnly = 0`) e fontes suavizadas (`FontSmoothing = "2"`).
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

### 2. Aba "Informações OEM"

Permite personalizar os dados de fabricante e suporte exibidos nas propriedades do sistema do Windows (`HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\OEMInformation`), com pré-visualização ao vivo do logotipo à direita.

**Campos disponíveis:**
- **Fabricante**
- **Modelo**
- **Telefone de Suporte** *(formatado automaticamente para `(00) 0 0000-0000` ao salvar)*
- **Horário de Atendimento**
- **Site**
- **Logo (.bmp)**

**Fluxo de uso:**
1. Opcionalmente, clique em **Preencher Padrão Iryon** para carregar os valores base e editar apenas o necessário.
2. Para o logotipo, clique em **Selecionar PNG/JPG...** e escolha qualquer imagem `.png`, `.jpg`, `.jpeg` ou `.bmp`. O programa converte e redimensiona automaticamente para **BMP 24-bit 120×120 pixels**, salvando em `C:\Windows\System32\oemlogo.bmp` e exibindo na pré-visualização.
   - *Dica:* colar um caminho `.png`/`.jpg` diretamente no campo e clicar em salvar também dispara a conversão automática.
3. Clique em **Salvar Informações OEM** para gravar no Registro. Campos deixados em branco são removidos da chave OEM.
4. Para apagar todas as informações OEM do Registro, clique em **Limpar / Remover**.

---

### 3. Aba "Programas Essenciais"

Permite instalar aplicativos de terceiros silenciosamente via `winget` sem travar a interface gráfica. Caso o `winget` não esteja presente no sistema, um aviso com o botão **Instalar Winget** é exibido no topo da aba.

**Catálogo atual:**
- **Navegadores:** Mozilla Firefox, Google Chrome, Vivaldi.
- **Utilitários e Produtividade:** Pacote Office (Microsoft 365), PDFgear, WinRAR.
- *(Passe o mouse sobre o ícone **`(i)`** de cada card para visualizar o identificador `winget` do pacote).*

**Fluxo de uso:**
1. Marque os programas desejados (ou use **Selecionar Todos** / **Limpar Seleção**).
2. Clique em **Instalar Selecionados**.
3. Acompanhe o status em tempo real ao lado de cada item e aguarde o modal de conclusão.

---

## Como Expandir o Projeto

### Adicionar uma nova otimização
1. Adicione uma variante ao enum `OptimizationId` em [src/optimizations.rs](src/optimizations.rs).
2. Inclua o item em `load_optimizations_for_os()`, adicione a descrição amigável em `friendly_description()` ([src/gui.rs](src/gui.rs)) e implemente `is_applied()` e `set_applied()`.

### Adicionar um novo programa (`winget`)
1. Consulte o ID exato com `winget search <nome>`.
2. Adicione uma nova entrada `ProgramEntry` na constante `ESSENTIAL_PROGRAMS` em [src/programs.rs](src/programs.rs) (e opcionalmente o ícone em [src/program_icons.rs](src/program_icons.rs)). A interface criará o card automaticamente.
