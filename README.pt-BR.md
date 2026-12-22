<p align="center">
  <img src="assets/logo.svg" width="96" alt="Logo do Kitsune">
</p>

<h1 align="center">Kitsune</h1>

<p align="center"><strong>Um cliente leve e bonito para o Tailscale CLI, feito com muito carinho.</strong></p>

<p align="center">
  <a href="LICENSE"><img alt="Licença: GPL-3.0" src="https://img.shields.io/badge/license-GPL--3.0-blue.svg"></a>
  <a href="https://github.com/nerdydoodles/kitsune/releases/latest"><img alt="Última release" src="https://img.shields.io/github/v/release/nerdydoodles/kitsune"></a>
  <a href="https://github.com/sponsors/cesardonascimento"><img alt="Sponsor" src="https://img.shields.io/badge/Sponsor-%E2%9D%A4-ea4aaa?logo=githubsponsors&logoColor=white"></a>
</p>

<p align="center">🇺🇸 <a href="README.md">English</a></p>

<br>

<p align="center">
  <a href="https://www.producthunt.com/products/kitsune-2?embed=true&utm_source=badge-featured&utm_medium=badge&utm_campaign=badge-kitsune-2" target="_blank" rel="noopener noreferrer">
    <img src="https://api.producthunt.com/widgets/embed-image/v1/featured.svg?post_id=1348594&theme=dark" alt="Kitsune - A light, beautiful Linux GUI client for the Tailscale CLI | Product Hunt" width="250" height="54">
  </a>
</p>

## Sobre

O nome Kitsune vem da raposa do folclore japonês — quanto mais velha e
poderosa ela fica, mais caudas ganha.

O Kitsune existe pra descomplicar o uso do Tailscale: enquanto um cliente
gráfico oficial não é lançado, esse app te dá uma janela nativa e bonita em
volta do CLI `tailscale` que você já tem instalado na máquina. Tudo que dá
pra fazer por linha de comando — conectar, trocar de conta, configurar um
exit node, ajustar preferências, e mais — dá pra fazer por aqui, de um jeito
simples e bonito.

## Apoio

Se o Kitsune te foi útil, considere apoiar o desenvolvimento dele pelo
[GitHub Sponsors](https://github.com/sponsors/cesardonascimento). Qualquer
apoio ajuda a manter o projeto vivo. Obrigado! 💜

## Instalação

O Kitsune precisa do CLI `tailscale` instalado e do `tailscaled` rodando:

```sh
curl -fsSL https://tailscale.com/install.sh | sh
sudo systemctl enable --now tailscaled
```

Depois, pegue o pacote certo pra sua distro na página de
[Releases](https://github.com/nerdydoodles/kitsune/releases/latest) e
instale:

**Fedora / baseado em RPM:**

```sh
sudo dnf install ./kitsune-*.rpm
```

**Debian / Ubuntu:**

```sh
sudo apt install ./kitsune_*.deb
```

**Qualquer outra distro (AppImage):**

```sh
chmod +x ./kitsune-x86_64.AppImage
./kitsune-x86_64.AppImage
```

**Flatpak:**

```sh
flatpak install ./kitsune.flatpak
```

## Funcionalidades

A barra lateral do Kitsune fica sempre visível: o nome do seu dispositivo e
um switch grande pra conectar ou desconectar, um botão de sol/lua pra
alternar entre os temas claro e escuro, e a navegação pra cada tela abaixo.
Uma barrinha de **Terminal** no rodapé da janela expande num painel mostrando
cada comando `tailscale` que o Kitsune rodou e a saída dele — útil se você
quiser ver exatamente o que está acontecendo por baixo dos panos.

### Status

<img src="assets/screenshots/status.png" alt="Tela de Status" width="700">

- Estado da conexão, tailnet atual e os IPs do Tailscale desse dispositivo
  num relance, com cópia em um clique
- O exit node ativo, se você estiver usando um
- **Log out** e um atalho pro **Admin console** da sua tailnet
- Avisos de saúde do Tailscale aparecem automaticamente
- Um link de autenticação pronto pra abrir, se esse dispositivo ainda
  precisar fazer login

### Peers

<img src="assets/screenshots/peers.png" alt="Tela de Peers" width="700">

- Todas as máquinas da sua tailnet, com status online/offline em tempo real
- IP e sistema operacional de cada peer
- **Ping** em um clique, indo direto pra tela de Tools com o resultado
- Peers que podem atuar como exit node aparecem marcados

### Exit node

<img src="assets/screenshots/exit-node.png" alt="Tela de Exit node" width="700">

- Envia todo o tráfego de internet desse dispositivo através de qualquer
  peer que se ofereça como exit node
- Escolha **None** pra uma conexão direta
- **Allow LAN access** mantém sua rede local acessível mesmo com um exit
  node ativo
- Orientação passo a passo, com o comando exato, quando nenhum peer estiver
  oferecendo ser exit node no momento

### Preferences

<img src="assets/screenshots/preferences.png" alt="Tela de Preferences" width="700">

- Aceita configuração de DNS e rotas de sub-rede vindas do admin console
- **Shields Up** pra bloquear conexões recebidas não solicitadas
- Liga/desliga o servidor SSH e o web client do Tailscale
- Um "?" ao lado de qualquer coisa que precise de uma explicação rápida
- Mostra o operator user configurado, se houver

### Accounts

<img src="assets/screenshots/accounts.png" alt="Tela de Accounts" width="700">

- Todas as contas/tailnets em que você já fez login nesse dispositivo, numa
  lista só
- **Switch** (ou **Log in**) pra reconectar usando qualquer outra conta, com
  confirmação antes
- **Remove** esquece uma conta nesse dispositivo por completo, também com
  confirmação, já que não dá pra desfazer pelo próprio app
- A conta ativa aparece claramente marcada

### Tools

<img src="assets/screenshots/tools.png" alt="Tela de Tools" width="700">

- **Ping** em qualquer hostname ou IP da sua tailnet
- **Run netcheck** pra checar a conectividade com a própria rede do
  Tailscale
- Saída bruta aparece logo abaixo de cada comando

### Settings

<img src="assets/screenshots/settings.png" alt="Tela de Settings" width="700">

- **Start at login**, iniciando o Kitsune minimizado na bandeja
- **Close button minimizes to tray**, mantendo o app rodando em vez de
  fechar, onde existir uma bandeja do sistema
- **Regras de rede** (precisa do NetworkManager): em Wi-Fi não confiável,
  conecta e usa um exit node automaticamente; em Wi-Fi confiável e rede
  cabeada, conexão direta. As regras só agem quando a rede muda, então
  mudanças manuais continuam valendo
- Seletor de idioma (English / Português)
- Um card **About** com as versões instaladas do Kitsune e do Tailscale
- Um botão **Sponsor this project**

O Tailscale 1.88+ tem a própria bandeja (`tailscale systray`). Rodando junto
com o Kitsune, aparecem dois ícones que fazem a mesma coisa; o Kitsune avisa
uma vez. Pra ela não abrir mais no login, rode
`systemctl --user disable --now tailscale-systray` (se foi configurada com
`tailscale configure systray --enable-startup=systemd`) ou apague
`~/.config/autostart/tailscale-systray.desktop` (`--enable-startup=freedesktop`).

## Próximos releases

- Verificação de atualizações dentro do próprio app
- Localização para mais idiomas
- Pacotes nativos para mais distros
- Corrigir o "minimizar para a bandeja" na versão Flatpak (ela cai pro
  Wayland nesse pacote, que não suporta esconder/mostrar a janela da
  mesma forma que os outros pacotes fazem via X11)
