# Iryon Setup

Utilitário desktop nativo, leve e portátil escrito em **Rust** (`eframe`/`egui`) para otimização pós-instalação do **Windows 10** e **Windows 11**, personalização de informações OEM e instalação silenciosa de programas essenciais.

---

## Requisitos de Sistema

- **Sistema Operacional:** Windows 10 (Build `10240` ou superior) ou Windows 11 (Build `22000` ou superior), edição Desktop (`Workstation`).
  - *Sistemas incompatíveis (Linux, macOS, Windows 7/8 ou Windows Server) são bloqueados na inicialização com um diálogo de erro.*
- **Privilégios:** Execução como **Administrador** (solicitada automaticamente via UAC pelo manifesto embutido no executável).
- **Para instalação de programas:** `winget.exe` (*Instalador de Aplicativo* da Microsoft Store) disponível no sistema.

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
    ├── main.rs                 # Guarda de SO e inicialização da janela egui
    ├── os.rs                   # Detecção exata via RtlGetVersion (ntdll) e MessageBoxW
    ├── gui.rs                  # Interface gráfica em abas (Otimizações, OEM e Programas)
    ├── optimizations.rs        # Leitura bidirecional e aplicação das otimizações
    ├── oem.rs                  # Edição de OEMInformation e conversão PNG/JPG → BMP 120×120
    ├── programs.rs             # Catálogo e fila assíncrona de instalação via winget
    └── system/
        ├── mod.rs              # Módulo de acesso ao sistema
        ├── registry.rs         # Helpers diretos para HKLM/HKCU (DWORD, SZ, BINARY)
        └── powershell.rs       # Execução silenciosa (CREATE_NO_WINDOW) de PowerShell e sc.exe
```

---

## Compilação e Execução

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

Ao abrir o aplicativo, o **Iryon Setup** identifica automaticamente a versão do Windows no canto superior direito e exibe apenas as opções compatíveis com o sistema detectado.

### 1. Aba "Otimizações do Sistema"

A tela realiza uma **leitura bidirecional** do Registro e dos pacotes instalados antes de exibir os checkboxes:
- **Checkbox marcado ao abrir:** a otimização já está ativa no sistema.
- **Checkbox com `*`:** indica alteração pendente (ainda não salva).
- **Reversão:** desmarque uma opção já aplicada e salve para restaurar a configuração padrão *(exceto pacotes Appx já desinstalados)*.

**Fluxo de uso:**
1. Marque ou desmarque as otimizações desejadas.
2. Clique em **Salvar / Aplicar Alterações** no rodapé.
3. Caso alguma alteração visual ou da barra de tarefas exija recarregar a interface do Windows, o botão **Reiniciar Explorer** aparecerá no rodapé.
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

Permite personalizar os dados de fabricante e suporte exibidos nas propriedades do sistema do Windows (`HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\OEMInformation`).

**Campos disponíveis:**
- `Manufacturer` (Fabricante)
- `Model` (Modelo)
- `SupportPhone` (Telefone)
- `SupportHours` (Horário de Atendimento)
- `SupportURL` (Site / URL)
- `Logo` (Caminho do logotipo `.bmp`)

**Fluxo de uso:**
1. Opcionalmente, clique em **Preencher Padrão Iryon** para carregar os valores base e editar apenas o necessário.
2. Para o logotipo, clique em **Selecionar PNG/JPG...** e escolha qualquer imagem `.png`, `.jpg`, `.jpeg` ou `.bmp`. O programa converte e redimensiona automaticamente para **120×120 pixels em `.bmp`**, salvando em `C:\Windows\System32\oemlogo.bmp`.
   - *Dica:* colar um caminho `.png`/`.jpg` diretamente no campo e clicar em salvar também dispara a conversão automática.
3. Clique em **Salvar Informações OEM** para gravar no Registro. Campos deixados em branco são removidos da chave OEM.
4. Para apagar todas as informações OEM do Registro, clique em **Limpar / Remover**.

---

### 3. Aba "Programas Essenciais"

Permite instalar aplicativos de terceiros silenciosamente via `winget` sem travar a interface gráfica.

**Catálogo atual:**
- **Navegadores:** Mozilla Firefox (`Mozilla.Firefox`), Google Chrome (`Google.Chrome`), Vivaldi (`Vivaldi.Vivaldi`).
- **Utilitários e Produtividade:** Pacote Office (`Microsoft.Office`), PDFgear (`PDFgear.PDFgear`), WinRAR (`RARLab.WinRAR`).

**Fluxo de uso:**
1. Marque os programas desejados (ou use **Selecionar Todos** / **Limpar Seleção**).
2. Clique em **Instalar Selecionados**.
3. Acompanhe o status em tempo real ao lado de cada item (`Instalando...`, `Instalado` ou `Erro`).

---

## Como Expandir o Projeto

### Adicionar uma nova otimização
1. Adicione uma variante ao enum `OptimizationId` em [src/optimizations.rs](src/optimizations.rs).
2. Inclua o item em `load_optimizations_for_os()`.
3. Implemente a leitura do estado atual em `is_applied()` e a aplicação/reversão em `set_applied()`.

### Adicionar um novo programa (`winget`)
1. Consulte o ID exato com `winget search <nome>`.
2. Adicione uma nova entrada `ProgramEntry` na constante `ESSENTIAL_PROGRAMS` em [src/programs.rs](src/programs.rs). A interface criará o checkbox automaticamente.
