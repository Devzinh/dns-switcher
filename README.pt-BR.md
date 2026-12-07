<p align="center">
  <img src="assets/logo.svg" alt="" width="180">
</p>

<h1 align="center">DNS Switcher</h1>

<p align="center">
  Troque o DNS do Windows em um clique e descubra qual resolvedor responde mais rápido a partir da sua rede.
</p>

<p align="center">
  <a href="https://github.com/Devzinh/dns-switcher/releases">Baixar</a> &nbsp;&nbsp; <a href="#como-funciona">Como funciona</a> &nbsp;&nbsp; <a href="#roadmap">Roadmap</a>
</p>

<p align="center">
  <a href="README.md">English</a> &nbsp;|&nbsp; <b>Português</b>
</p>

<br>

Para Windows 10 e 11. Um instalador pequeno coloca o app, um serviço do Windows que aplica o DNS sem prompt do UAC e um ícone na área de notificação. Sem telemetria e sem conta.

<p align="center">
  <img src="assets/query.svg" alt="Consulta DNS em hexadecimal e o tempo de resposta de cada resolvedor" width="100%">
</p>

Acima está o primeiro pacote que o **Achar o mais rápido** envia a cada resolvedor. Ele é uma das 13 consultas por resolvedor (com cache, fria, localização e CDN, descritas abaixo), e fica selecionado quem tiver a melhor nota geral, não simplesmente quem responder primeiro.

## O que faz

<img src="assets/screenshot.pt-BR.png" alt="Janela do DNS Switcher no modo simples" width="380" align="right">

**Modo simples.** Cinco resolvedores conhecidos, cada um com uma linha dizendo para que serve. Escolha um e clique em **Aplicar DNS**. O botão **Usar automático** devolve o DNS do seu provedor.

**Modo avançado.** 47 resolvedores em três grupos: uso geral, bloqueio de malware e filtro para família. Também tem IPv6, servidor personalizado e escolha do adaptador de rede.

**Achar o mais rápido** mede todos os servidores da tela, **inclusive o DNS do seu próprio provedor** (o que o roteador entrega), e seleciona o melhor. "Melhor" é o tempo para resolver um nome somado ao tempo para chegar ao servidor para onde aquele DNS te manda, então um resolvedor que responde rápido mas aponta para outro país não vence. Quando o DNS do provedor é o melhor, o app recomenda mantê-lo. **Limpar cache** limpa o cache do Windows, então a troca vale na hora. A janela também mostra qual DNS o adaptador está usando agora.

<br clear="right">

<img src="assets/screenshot-advanced.pt-BR.png" alt="Modo avançado com mediana, p95, jitter, perda, consulta fria, tempo de CDN e localização de cada resolvedor" width="100%">

No modo avançado cada servidor ganha uma linha de medições:

| Coluna | Significado |
|---|---|
| Mediana | Valor do meio de 5 consultas a um nome popular, que já está no cache do resolvedor |
| p95 | A mais lenta dessas consultas. Se ficar muito acima da mediana, o servidor é instável |
| Jitter | Quanto o tempo varia, em média, de uma consulta para a seguinte |
| Perda | Consultas sem resposta em até 500 ms. Âmbar a partir de 10%, vermelho a partir de 20% |
| Fria | Mediana de 3 consultas a nomes aleatórios que o resolvedor nunca viu, então ele precisa buscá-los nos servidores autoritativos (limite de 2 s cada). É o que você sente ao abrir um site pela primeira vez |
| CDN | Tempo para conectar nos servidores para onde esse resolvedor te manda em três grandes CDNs (Akamai, Microsoft, Amazon), mediana dos três. Medindo do Brasil, resolvedores na Europa mandaram os três para servidores a cerca de 200 ms, enquanto os próximos ficaram entre 4 e 12 ms. Aparece em âmbar a partir de 80 ms |
| Local | De onde o resolvedor busca os nomes. O app pergunta `whoami.akamai.net` a ele, o que devolve o endereço que o resolvedor usa para sair para a internet, e geolocaliza esse endereço com o [ipinfo.io](https://ipinfo.io) (ou o [ipwho.is](https://ipwho.is), se o primeiro falhar). Passe o mouse para ver o endereço, a rede e o site anycast que o resolvedor informa. A cidade é aproximada; o país e a rede são confiáveis |

## Como funciona

O [guia técnico](docs/TECNICO.pt-BR.md) explica o código trecho a trecho, para engenheiros que não programam em Rust.

Para trocar o DNS, o app só usa ferramentas que já vêm no Windows. Para medir, usa sockets UDP e TCP comuns, mais uma requisição HTTPS por resolvedor para localizá-lo.

| Etapa | O que acontece |
|---|---|
| Listar adaptadores | Lê `netsh interface ipv4 show interfaces` pelas colunas, então funciona com o Windows em qualquer idioma. Ignora o loopback. |
| Medir | Monta consultas DNS à mão (RFC 1035) e envia por UDP à porta 53: 5 consultas a `www.google.com` com 80 ms de intervalo, 3 consultas a nomes aleatórios dentro de `google.com`, uma consulta A de `whoami.akamai.net`, uma consulta CHAOS TXT `id.server` e consultas A de `www.akamai.com`, `www.microsoft.com` e `www.amazon.com`, seguidas de uma conexão TCP na porta 443 de cada endereço devolvido. Uma resposta só vale se trouxer o mesmo id de transação e a marca de resposta. Cada consulta tem limite de 500 ms (2 s nas consultas frias), e 6 servidores são medidos ao mesmo tempo. |
| Localizar | Geolocaliza o endereço devolvido por `whoami.akamai.net` com o ipinfo.io, ou o ipwho.is se o primeiro falhar. Endereços privados são ignorados, e cada endereço é consultado uma vez só enquanto o app está aberto. |
| Classificar | Servidores com até 20% de perda vêm primeiro. Depois são ordenados por uma nota: a média entre as medianas da consulta com cache e da consulta fria, somada ao tempo de conexão na CDN. O DNS do seu provedor (via DHCP) é medido do mesmo jeito, sem vantagem. |
| Aplicar | `netsh interface ipv4 set dnsservers … static` para o servidor primário e `add dnsservers … index=2` para o secundário (família `ipv6` para IPv6). Tudo ou nada: os servidores anteriores são lidos do registro antes, o resultado é conferido depois, e se qualquer passo falhar o adaptador volta exatamente como estava. |
| Ler o DNS atual | Do registro (`Tcpip\Parameters\Interfaces\{GUID do adaptador}`: `NameServer`, `DhcpNameServer`, `DhcpDomain`), e não da saída do `netsh`, então não depende do idioma do Windows. |
| Restaurar | Volta IPv4 e IPv6 para DHCP. |
| Limpar cache | `ipconfig /flushdns`. |

Tudo o que toca a rede ou o sistema roda fora da thread da interface, que recebe o resultado por um canal. A janela nunca trava.

### App e serviço

```
 App DNS Switcher (seu usuário, sem admin)        DNS Switcher Service (LocalSystem)
 janela, ícone na bandeja, medições     ──────►  valida o pedido e executa
                                     pipe local   netsh / ipconfig do System32
```

Medir não exige permissão especial, então o próprio app faz isso. Aplicar o DNS, voltar ao DHCP e limpar o cache vão para o serviço pelo pipe local `\\.\pipe\DnsSwitcherService`:

- O pipe aceita SYSTEM e Administradores, além de usuários conectados neste computador. Conexões pela rede são recusadas.
- Cada pedido é uma linha, com um conjunto fixo de comandos. Os endereços precisam ser IPs válidos da família pedida. O adaptador precisa existir, e o próprio serviço descobre o índice da interface.
- Os comandos são iniciados do `System32` pelo caminho completo, nunca por um shell, e só recebem endereços validados e um número como argumentos.
- O caminho do serviço fica entre aspas na configuração do serviço.

O app grava um único valor no registro, e só se você ligar **Iniciar com o Windows**: `DNS Switcher` em `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`. A configuração de DNS em si fica com o Windows.

```
src/
  main.rs       interface (egui), modos simples e avançado
  lib.rs        módulos compartilhados entre o app e os testes
  i18n.rs       textos da interface em inglês e português do Brasil
  theme.rs      cores, fontes e estilo dos componentes
  tray.rs       ícone na área de notificação, menu e Iniciar com o Windows
  service.rs    o serviço do Windows e seu pipe, e o lado cliente do app
  ipc.rs        formato e validação dos pedidos
  update.rs     busca da release, verificação de assinatura e hash
  updater.rs    atualizações automáticas dentro do serviço
  sys.rs        netsh, ipconfig, adaptadores, aplicação tudo-ou-nada com rollback
  netcfg.rs     DNS atual, do DHCP e domínio local, lidos do registro
  probe.rs      consultas DNS por UDP, tempo de conexão na CDN, leitura das respostas e estatísticas
  geo.rs        localização dos resolvedores pelo ipinfo.io / ipwho.is
  providers.rs  lista de resolvedores IPv4 e IPv6 por grupo
tests/
  live_resolvers.rs  mede todos os endereços da lista (ignorado por padrão)
installer/
  dns-switcher.iss   script do Inno Setup
docs/
  TECNICO.pt-BR.md   guia técnico do código
```

## Instalação

Baixe **`DNS-Switcher-Setup-<versão>.exe`** em [Releases](https://github.com/Devzinh/dns-switcher/releases) e execute. O instalador pede permissão de administrador uma vez e instala:

- o app em `Arquivos de Programas\DNS Switcher`, com atalho no Menu Iniciar e desinstalação em **Configurações → Aplicativos**;
- o **DNS Switcher Service**, que aparece no `services.msc`. Ele é a única parte que altera configurações de rede, então o app abre sem prompt do UAC;
- opcionalmente, uma entrada que inicia o DNS Switcher na área de notificação quando você entra no Windows;
- opcionalmente, atualizações automáticas (veja [Atualizações](#atualizações)).

Fechar a janela mantém o DNS Switcher na área de notificação. Clique no ícone para abrir, ou clique com o botão direito para trocar rápido, usar **Automático**, **Achar o mais rápido** e **Iniciar com o Windows**. **Sair** nesse menu encerra o app.

Desinstalar por **Configurações → Aplicativos** para e remove o serviço e a entrada de inicialização. O DNS atual não é alterado; clique em **Usar automático** antes se quiser voltar ao DNS do seu provedor.

O executável e o instalador ainda não têm assinatura digital, então o SmartScreen pode avisar: clique em **Mais informações** e depois em **Executar assim mesmo**. A [política de assinatura de código](CODE_SIGNING.md) (code signing policy) explica como as versões são compiladas e serão assinadas. Cada release traz os hashes SHA-256, e o `dns_switcher.exe` traz informações de versão que você confere em **Propriedades → Detalhes**.

### Sem instalar

O `dns_switcher.exe` também roda sozinho. Sem o serviço ele consegue medir os resolvedores, mas para aplicar o DNS precisa ser aberto com **Executar como administrador**.

### Compilando

```powershell
git clone https://github.com/Devzinh/dns-switcher.git
cd dns-switcher
cargo build --release
& "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" installer\dns-switcher.iss
```

Isso gera `target\release\dns_switcher.exe` e `installer\Output\DNS-Switcher-Setup-<versão>.exe`. É preciso ter o Rust estável ([rustup.rs](https://rustup.rs)) e, para o instalador, o [Inno Setup 6](https://jrsoftware.org/isinfo.php).

Os testes rodam com `cargo test`. `cargo test -- --ignored --nocapture` também mede o 1.1.1.1 pela rede.

O que mudou em cada versão está no [changelog](CHANGELOG.md).

## Atualizações

Com **Manter o DNS Switcher atualizado automaticamente** marcado na instalação, ou **Atualizar automaticamente** ligado no menu da área de notificação, o serviço do DNS Switcher consulta a última versão deste repositório a cada seis horas e instala versões novas sozinho, sem prompt do UAC. **Procurar atualizações** no mesmo menu verifica na hora.

Uma atualização só é instalada se passar em todas as verificações:

- Vem de uma release publicada deste repositório no GitHub, por HTTPS, e a versão é mais nova que a instalada. Uma versão antiga nunca é aceita como atualização.
- O `SHA256SUMS.txt` da release traz uma assinatura Ed25519 feita pelo workflow de release com uma chave guardada como secret do GitHub Actions. O app traz a chave pública ([`update-key.pub`](update-key.pub)) embutida e recusa qualquer outra assinatura.
- O instalador baixado bate com o hash assinado.
- O instalador é salvo em `Program Files\DNS Switcher\updates`, onde só administradores gravam, então não pode ser trocado entre a verificação e a instalação.

Se o ícone da bandeja estava aberto, ele reabre depois da atualização. As atualizações só falam com `api.github.com` e `github.com`, e não enviam nada além do próprio pedido.

## Resolvedores incluídos

| Grupo | Para quê | Exemplos |
|---|---|---|
| Padrão | Uso geral | Cloudflare, Google, Quad9, Gcore, Control D, AdGuard, OpenDNS, NextDNS, CIRA Canadian Shield, DNS4EU, DNS.SB, AliDNS |
| Seguro | Bloqueia malware e phishing | Cloudflare 1.1.1.2, Quad9 com ECS, Control D, CIRA Protected, CleanBrowsing Secure, DNS4EU Protective |
| Família | Bloqueia conteúdo adulto | Cloudflare 1.1.1.3, OpenDNS FamilyShield, Control D Family, CIRA Family, AdGuard Family |

A lista completa está em [`src/providers.rs`](src/providers.rs). Todos os endereços dela responderam em um teste ao vivo antes da publicação. Os serviços mudam de dono com o tempo (os DNS públicos da Verisign e da Neustar hoje são o UltraDNS Public), e um servidor que para de responder aparece com 100% de perda e nunca é escolhido.

Para conferir a lista inteira a partir da sua conexão:

```powershell
cargo test --release --test live_resolvers -- --ignored --nocapture
```

## Roadmap

### Fastest DNS com IA

Hoje, **Achar o mais rápido** cronometra uma lista fixa. A ideia é que ele passe a responder a pergunta que importa: *este DNS vai melhorar a minha conexão, daqui, agora?*

- [ ] Você usa a sua própria chave de API (Claude, OpenAI e outros). Ela fica guardada no Gerenciador de Credenciais do Windows e não passa por nenhum servidor do projeto.
- [ ] Pesquisa na web os resolvedores do ano atual: serviços novos, IPs que mudaram, serviços encerrados e mudanças na política de registro de dados. A lista embutida passa a ser só um ponto de partida.
- [ ] Localiza a sua conexão: IP público, operadora (ASN) e região.
- [x] Mostra de onde cada resolvedor busca os nomes: cidade, país e rede, via `whoami.akamai.net` e geolocalização de IP. *(0.1.3)*
- [x] Mede o DNS do seu provedor com os mesmos testes e recomenda mantê-lo quando ele vence. *(0.1.3)*
- [x] Avalia a resposta, não só a velocidade: conecta nos servidores de CDN para onde cada resolvedor aponta e soma esse tempo à nota. *(0.1.3)*
- [x] Descobre qual servidor do resolvedor está respondendo de fato. O mesmo IP existe em vários países (anycast), e uma consulta `CHAOS TXT id.server` revela qual deles atendeu. *(0.1.1; falta o NSID, RFC 5001)*
- [ ] Verifica se o resolvedor repassa parte do seu IP para as CDNs (EDNS Client Subnet, RFC 7871). Isso decide para qual servidor do YouTube ou da Netflix você é enviado.
- [x] Mede várias vezes cada servidor e calcula mediana, p95, variação e perda. Também separa resposta em cache de consulta completa, usando domínios aleatórios. *(0.1.1; 3 consultas frias com o mesmo peso na classificação desde a 0.1.3)*
- [ ] Gera uma nota com explicação: em linguagem simples para quem é leigo e com os números para quem quer conferir.
- [ ] Continua funcionando como hoje para quem não informar uma chave.

### Rede e segurança

- [ ] DNS criptografado (DoH e DoT), usando o suporte nativo do Windows 11
- [ ] Verificar se o resolvedor valida DNSSEC
- [ ] Detectar quando o provedor intercepta consultas ou redireciona domínios inexistentes
- [ ] Detectar vazamento de DNS com VPN ligada

### Uso diário

- [x] Ícone na bandeja com troca rápida *(0.1.1)*
- [ ] Perfis por rede (casa, trabalho, Wi-Fi público)
- [x] Instalador e serviço do Windows, para o app rodar sem permissão de administrador *(0.1.1)*
- [x] Atualizações automáticas assinadas, pelo serviço *(0.1.2)*
- [ ] Assinar o executável e o instalador pela [SignPath Foundation](https://signpath.org), que assina projetos open source de graça. Pedido feito em novembro de 2026; a fundação pediu mais adoção antes
- [ ] Publicar no winget (`winget install Devzinh.DNSSwitcher`). Enviado, aguardando revisão
- [x] Interface em inglês e português do Brasil, seguindo o idioma do Windows *(0.1.4)*
- [ ] Interface em espanhol
- [ ] Linha de comando para scripts: `dns_switcher --apply cloudflare --adapter "Wi-Fi"`

## Perguntas frequentes

<details>
<summary>O DNS do meu provedor não costuma ser o melhor?</summary>
<br>
Muitas vezes, sim: ele fica perto de você e as CDNs sabem onde estão os usuários dele. Por isso o **Achar o mais rápido** mede ele junto com os resolvedores públicos e recomenda mantê-lo quando ele vence. Trocar vale a pena quando ele é lento ou instável, ou quando você quer filtro de malware ou para família.
</details>

<details>
<summary>Os nomes da minha rede local continuam funcionando?</summary>
<br>
Nomes que só o seu roteador conhece (por exemplo `impressora.lan` ou `nas.home`) são resolvidos pelo DNS do roteador. Um resolvedor público não os conhece, então eles podem parar de funcionar depois da troca. Quando a sua rede anuncia um domínio local, o app avisa depois de aplicar. **Usar automático** volta tudo ao normal. Se você depende de nomes locais, o melhor é trocar o DNS no roteador, que continua respondendo pelos nomes locais.
</details>

<details>
<summary>Trocar o DNS aumenta a velocidade de download?</summary>
<br>
Não diretamente. O DNS só traduz nomes em endereços. O ganho está no tempo até a primeira conexão com cada site. Além disso, dependendo do resolvedor, a CDN pode te mandar para um servidor mais próximo, e isso afeta streaming e jogos.
</details>

<details>
<summary>Por que o mais rápido para mim não é o mais rápido para outra pessoa?</summary>
<br>
Resolvedores públicos usam anycast: o mesmo IP existe em vários lugares do mundo. Qual deles te atende depende do caminho que a sua operadora escolhe, não da distância no mapa. Por isso a medição precisa ser feita na sua conexão.
</details>

<details>
<summary>O app coleta algum dado?</summary>
<br>
Não. Não há telemetria nem conta. Quando você clica em **Achar o mais rápido**, ele envia consultas de teste aos resolvedores da tela, conecta nos servidores de CDN que eles devolvem e pergunta ao ipinfo.io (ou ao ipwho.is) onde fica o endereço de cada resolvedor. Com as atualizações automáticas ligadas, o serviço consulta as releases deste repositório no GitHub a cada seis horas. Nada além disso sai do seu computador. Os detalhes estão na [seção de privacidade](CODE_SIGNING.md#privacy).
</details>

<details>
<summary>Como desfazer?</summary>
<br>
Clique em <b>Usar automático</b> no modo simples ou em <b>Restaurar padrão</b> no avançado. Isso equivale a <code>netsh interface ipv4 set dnsservers name="Wi-Fi" dhcp</code>, mais o mesmo comando para IPv6.
</details>

## Contribuir

Para adicionar ou corrigir um resolvedor, edite `src/providers.rs` e coloque no pull request o link para a página oficial do serviço. Para adicionar um idioma, siga os passos no topo de `src/i18n.rs`: o compilador aponta qualquer texto que faltar na tradução. Antes de abrir o PR, rode `cargo fmt` e `cargo clippy`.

Ao relatar um bug, informe a versão e o idioma do Windows e cole a saída de `netsh interface ipv4 show interfaces`.

## Code signing policy

As versões ainda não têm assinatura de código. A partir da 0.1.2 elas são compiladas pelo GitHub Actions a partir deste repositório, e cada arquivo traz uma atestação de procedência que você confere com `gh attestation verify <arquivo> -R Devzinh/dns-switcher`. O projeto vai se candidatar de novo à assinatura gratuita da SignPath Foundation quando tiver mais adoção. Papéis da equipe, a declaração de privacidade e o que o instalador altera estão em [CODE_SIGNING.md](CODE_SIGNING.md).

## Licença

[MIT](LICENSE)
