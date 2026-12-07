# Guia técnico do código

Este guia explica o código do DNS Switcher para quem é engenheiro de software mas não programa em Rust. O código-fonte quase não tem comentários de propósito: a explicação mora aqui, e os trechos citados são cópias exatas dos arquivos.

1. [Mapa do projeto](#1-mapa-do-projeto)
2. [Rust em 10 minutos](#2-rust-em-10-minutos)
3. [Arquitetura: dois processos e um pipe](#3-arquitetura-dois-processos-e-um-pipe)
4. [`probe.rs`: medindo um DNS byte a byte](#4-probers-medindo-um-dns-byte-a-byte)
5. [`geo.rs`: de onde o DNS busca os nomes](#5-geors-de-onde-o-dns-busca-os-nomes)
6. [`ipc.rs`: o protocolo entre app e serviço](#6-ipcrs-o-protocolo-entre-app-e-serviço)
7. [`service.rs`: o serviço do Windows](#7-servicers-o-serviço-do-windows)
8. [`sys.rs` e `netcfg.rs`: mexendo na rede](#8-sysrs-e-netcfgrs-mexendo-na-rede)
9. [`update.rs` e `updater.rs`: atualização assinada](#9-updaters-e-updaterrs-atualização-assinada)
10. [`main.rs` e `tray.rs`: a interface](#10-mainrs-e-trayrs-a-interface)
11. [Build, instalador e CI](#11-build-instalador-e-ci)
12. [Resumo das defesas de segurança](#12-resumo-das-defesas-de-segurança)

---

## 1. Mapa do projeto

O projeto gera **um único executável**, `dns_switcher.exe`, que se comporta de três jeitos conforme o argumento:

| Como é iniciado | Papel | Roda como |
|---|---|---|
| `dns_switcher.exe` | Janela e ícone na bandeja | Seu usuário, sem admin |
| `dns_switcher.exe --tray` | Só o ícone na bandeja (início com o Windows) | Seu usuário |
| `dns_switcher.exe --service` | Serviço do Windows (iniciado pelo próprio Windows) | LocalSystem |

O código é dividido em **biblioteca** (`src/lib.rs`, lógica pura e testável) e **executável** (`src/main.rs`, coisas do Windows e interface):

```
src/
  lib.rs         declara os módulos da biblioteca
  providers.rs   lista de resolvedores
  probe.rs       consultas DNS por UDP e estatísticas
  geo.rs         geolocalização do endereço de saída do DNS
  ipc.rs         formato e validação das mensagens app ⇄ serviço
  update.rs      busca da release, assinatura e hash
  i18n.rs        textos da interface (inglês e português do Brasil)
  theme.rs       cores, fontes e estilo

  main.rs        interface (egui) e ponto de entrada
  service.rs     serviço do Windows e o pipe
  sys.rs         netsh, ipconfig, adaptadores
  netcfg.rs      leitura da configuração de DNS no registro
  updater.rs     atualização automática dentro do serviço
  tray.rs        ícone na área de notificação
```

Por que dividir: os testes ficam na biblioteca. O executável não tem testes próprios (`test = false` no `Cargo.toml`) porque o código dele depende de Windows, rede e janela.

---

## 2. Rust em 10 minutos

Só o necessário para ler este código.

**`Option<T>`**: "talvez tenha um valor". É `Some(valor)` ou `None`. Rust não tem `null`.
**`Result<T, E>`**: "deu certo ou deu erro". É `Ok(valor)` ou `Err(erro)`. Rust não tem exceções.

**O operador `?`** é o atalho mais usado no código. Em `let sock = UdpSocket::bind(bind).ok()?;`:
- `bind(...)` devolve um `Result`;
- `.ok()` transforma em `Option` (descartando o detalhe do erro);
- `?` diz: "se for `None`, saia da função agora devolvendo `None`; se for `Some(x)`, continue com `x`".

É o equivalente a um `if (x == null) return null;` a cada passo, só que em uma letra.

**`match`** é um `switch` que obriga a tratar todos os casos e consegue "desmontar" valores:

```rust
            0 => return Some(pos + 1),
            l if l & 0xC0 == 0xC0 => return Some(pos + 2),
            l => pos += 1 + l as usize,
```

Lê-se: se o byte é 0, faça isso; se tem os dois bits de cima ligados, faça aquilo; qualquer outro valor (chamado de `l`), faça o terceiro.

**`let Some(x) = ... else { ... };`**: "tente extrair; se não der, execute o `else`, que precisa sair da função".

**Referências e posse.** `&x` empresta `x` sem copiar. `&mut x` empresta podendo alterar. `&[u8]` é uma "fatia": uma visão de um pedaço de um vetor de bytes, sem cópia. Quando o código faz `msg.get(pos..pos + 10)?`, ele pega 10 bytes a partir de `pos`, e **recebe `None` em vez de travar se o pacote for menor**. Por isso o parser de DNS não quebra com pacote malformado.

**Closures** são funções anônimas: `|x| x + 1`. `move ||` faz a closure levar consigo as variáveis que usa, necessário quando ela vai rodar em outra thread.

**Iteradores** encadeiam transformações, como streams em Java ou LINQ em C#:

```rust
        .filter_map(|h| resolve_a(ip, h).map(|a| (*h, a, connect_ms(a))))
```

Para cada host da CDN: resolve o endereço; se conseguir, monta a tupla (host, ip, tempo de conexão); se não, descarta.

**Threads e canais.** `thread::spawn(move || { ... })` cria uma thread. `mpsc::channel()` cria um canal: várias threads enviam (`tx.send`), uma recebe (`rx.try_recv`). É assim que a interface recebe resultados sem travar.

**`Arc<Mutex<T>>`**: `Arc` é um contador de referências seguro entre threads; `Mutex` garante que só uma thread mexe no valor por vez. `queue.lock()` trava, mexe e solta automaticamente no fim do bloco.

**`static`, `OnceLock`, `thread_local!`**: variáveis globais. `OnceLock` é preenchida uma única vez. `thread_local!` tem uma cópia por thread.

**`unsafe`** marca chamadas diretas à API do Windows (escrita em C). O Rust não consegue verificar ponteiros vindos de C, então o programador assume a responsabilidade dentro desse bloco. No projeto, `unsafe` aparece só em chamadas Win32 bem delimitadas.

**`#[cfg(windows)]`** é compilação condicional: o item só existe quando se compila para Windows.

**Macros** terminam com `!`: `format!`, `vec!`, `println!`. São geradores de código; leia como funções.

**`impl Bloco { fn ... }`** define métodos de um tipo, como os métodos de uma classe. `&self` é o `this`.

---

## 3. Arquitetura: dois processos e um pipe

```
 App (seu usuário)                                  Serviço (LocalSystem)
 ┌────────────────────────┐   \\.\pipe\DnsSwitcherService   ┌──────────────────────────┐
 │ janela, bandeja,       │ ───── "APPLY\tEthernet\t4\t…" ──►│ valida a linha           │
 │ medições (probe.rs)    │ ◄──── "OK\tDNS changed to …" ────│ executa netsh / ipconfig │
 └────────────────────────┘                                  │ atualizador (6 em 6 h)   │
                                                             └──────────────────────────┘
```

Medir não exige permissão nenhuma, então a própria janela mede. **Mudar** a configuração de rede exige administrador, então isso fica com o serviço. Assim a janela nunca pede UAC, e o código privilegiado é pequeno e fácil de auditar.

---

## 4. `probe.rs`: medindo um DNS byte a byte

### 4.1 O que é medido em cada resolvedor

`probe()` executa, nesta ordem:

| Medida | Como | Para quê |
|---|---|---|
| 5 consultas "com cache" | `www.google.com`, com 80 ms entre elas | velocidade no dia a dia (mediana, p95, jitter, perda) |
| 3 consultas "frias" | nomes aleatórios como `k3x9q0ab7mzt.google.com` | velocidade quando o nome nunca foi visto |
| `whoami.akamai.net` | consulta A | descobrir o IP de saída do DNS |
| `id.server` (classe CHAOS) | consulta TXT | nome do site anycast, quando o DNS informa |
| 3 hosts de CDN | A + conexão TCP na porta 443 | para onde o DNS te manda de verdade |

### 4.2 `exchange`: uma consulta UDP com cronômetro

```rust
fn exchange(ip: IpAddr, name: &str, qtype: u16, qclass: u16, timeout: Duration) -> Option<(u32, Vec<u8>)> {
    let bind = if ip.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" };
    let sock = UdpSocket::bind(bind).ok()?;
    sock.connect(SocketAddr::new(ip, 53)).ok()?;
    let id = random_u64() as u16;
    let query = build_query(id, name, qtype, qclass)?;
    let start = Instant::now();
    sock.send(&query).ok()?;
    let mut buf = [0u8; 1232];
    loop {
        let left = timeout.checked_sub(start.elapsed())?;
        sock.set_read_timeout(Some(left.max(Duration::from_millis(1)))).ok()?;
        let n = sock.recv(&mut buf).ok()?;
        if is_reply_to(&buf[..n], id) {
            return Some((start.elapsed().as_millis() as u32, buf[..n].to_vec()));
        }
    }
}
```

Linha a linha:
- `bind(... ":0")`: abre um socket UDP em uma porta local qualquer, escolhida pelo sistema.
- `connect(ip, 53)`: em UDP, `connect` não abre conexão; só fixa o destino e faz o sistema **descartar pacotes vindos de outros endereços**. É a primeira defesa contra respostas falsas.
- `random_u64() as u16`: o ID da transação, 16 bits aleatórios. A resposta precisa trazer o mesmo ID.
- `let mut buf = [0u8; 1232]`: buffer de 1232 bytes, o tamanho recomendado para respostas DNS por UDP sem fragmentação.
- O `loop` com `checked_sub`: calcula quanto tempo ainda resta. Se um pacote estranho chegar, ele é ignorado e a espera continua **com o tempo que sobrou**, não do zero. Quando o tempo acaba, `checked_sub` devolve `None` e o `?` encerra com "sem resposta".
- `buf[..n]`: só os `n` bytes que realmente chegaram.

### 4.3 `build_query`: montando o pacote DNS (RFC 1035)

```rust
    q.extend_from_slice(&id.to_be_bytes());
    q.extend_from_slice(&[0x01, 0x00]);
    q.extend_from_slice(&[0x00, 0x01]);
    q.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    for label in name.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            return None;
        }
        q.push(label.len() as u8);
        q.extend_from_slice(label.as_bytes());
    }
    q.push(0);
    q.extend_from_slice(&qtype.to_be_bytes());
    q.extend_from_slice(&qclass.to_be_bytes());
```

| Bytes | Conteúdo | No código |
|---|---|---|
| 2 | ID da transação | `id.to_be_bytes()` (big-endian, a ordem da rede) |
| 2 | Flags: `0x0100` = bit RD ligado ("recursion desired": resolva para mim) | `[0x01, 0x00]` |
| 2 | Quantas perguntas: 1 | `[0x00, 0x01]` |
| 6 | Contadores de respostas, autoridade e extras: 0 | `[0, 0, 0, 0, 0, 0]` |
| variável | O nome em "labels": cada parte com seu tamanho antes. `www.google.com` vira `3 www 6 google 3 com 0` | o `for` |
| 2 | Tipo: 1 = A (IPv4), 16 = TXT | `qtype` |
| 2 | Classe: 1 = IN (internet), 3 = CH (CHAOS) | `qclass` |

Labels vazios ou com mais de 63 caracteres são proibidos pelo protocolo, por isso o `return None`.

### 4.4 Lendo a resposta

```rust
fn is_reply_to(msg: &[u8], id: u16) -> bool {
    msg.len() >= 12 && u16::from_be_bytes([msg[0], msg[1]]) == id && msg[2] & 0x80 != 0
}
```

Só aceita a resposta se ela tem pelo menos o cabeçalho de 12 bytes, se o ID bate e se o bit QR (`0x80` do terceiro byte) está ligado, ou seja, se é uma **resposta** e não outra pergunta.

```rust
fn skip_name(msg: &[u8], mut pos: usize) -> Option<usize> {
    loop {
        let len = *msg.get(pos)?;
        match len {
            0 => return Some(pos + 1),
            l if l & 0xC0 == 0xC0 => return Some(pos + 2),
            l => pos += 1 + l as usize,
        }
    }
}
```

Pula um nome dentro da resposta. A parte mais sutil do protocolo é a **compressão**: para economizar espaço, um nome repetido é trocado por um ponteiro de 2 bytes, cujos dois primeiros bits valem `11` (por isso `& 0xC0 == 0xC0`). Ao ver um ponteiro, a função não segue o ponteiro (não precisa do nome, só de saber onde ele termina) e avança 2 bytes. Isso também evita laços infinitos com pacotes maliciosos que apontam para si mesmos.

`answers()` usa `skip_name` para pular a pergunta e percorrer as respostas, devolvendo pares `(tipo, dados)`. `first_a` procura a primeira resposta do tipo A com 4 bytes, que é um IPv4, e por isso funciona mesmo quando antes vêm registros CNAME (apelidos). `first_txt` faz o mesmo para TXT; nesse tipo, o texto vem em pedaços, cada um precedido do seu tamanho, e o `while` os concatena.

### 4.5 Nomes aleatórios para a consulta fria

```rust
fn random_u64() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut h = RandomState::new().build_hasher();
    h.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    h.write_u128(now.as_nanos());
    h.finish()
}
```

O projeto evita dependências extras para números aleatórios. `RandomState` é a semente aleatória que a biblioteca padrão do Rust usa nas tabelas hash, renovada pelo sistema operacional. Misturando um contador e o relógio em nanossegundos, cada chamada dá um valor diferente. Não é criptografia; é só para gerar IDs de transação e nomes que nenhum DNS tenha em cache. `random_label` converte isso em 12 caracteres `a-z0-9`.

### 4.6 Estatísticas e a nota final

```rust
    pub fn score(&self, use_cdn: bool) -> Option<u32> {
        let warm = self.median()?;
        let cold = self.cold_median().unwrap_or(COLD_TIMEOUT_MS as u32);
        let lookup = (warm + cold) / 2;
        Some(if use_cdn { lookup + self.cdn.unwrap_or(CDN_MISSING_PENALTY) } else { lookup })
    }
```

- **mediana com cache** (`warm`) e **mediana fria** (`cold`) pesam 50% cada;
- se as 3 frias falharem, conta o limite inteiro (2000 ms), ou seja, o DNS é punido;
- soma-se o tempo até a CDN; quem não conseguiu medir a CDN, quando os outros conseguiram, recebe 1000 ms de penalidade.

```rust
    pub fn rank_key(&self, use_cdn: bool) -> Option<(bool, u32, u32)> {
        let score = self.score(use_cdn)?;
        Some((self.loss_pct() > 20, score, self.p95().unwrap_or(score)))
    }
```

A chave de ordenação é uma tupla. Rust compara tuplas campo a campo, então: primeiro quem tem **até 20% de perda** (`false` vem antes de `true`), depois a **menor nota**, e no empate o **menor p95**. `best()` pega o mínimo dessa chave.

**p95** usa o método "nearest rank": ordena e pega a posição `ceil(0,95 × n)`. Com 5 amostras é a pior delas. **Jitter** é a média da diferença absoluta entre amostras consecutivas (`abs_diff`), a mesma ideia do RFC 3550 (RTP).

### 4.7 CDN

```rust
fn connect_ms(ip: Ipv4Addr) -> Option<u32> {
    let addr = SocketAddr::new(IpAddr::V4(ip), CDN_PORT);
    (0..2)
        .filter_map(|_| {
            let start = Instant::now();
            TcpStream::connect_timeout(&addr, Duration::from_millis(CDN_CONNECT_MS))
                .ok()
                .map(|_| start.elapsed().as_millis() as u32)
        })
        .min()
}
```

Faz duas tentativas de handshake TCP (SYN, SYN-ACK, ACK) na porta 443 e fica com a mais rápida. Isso mede só a distância de rede até o servidor que o DNS indicou, sem baixar nada e sem TLS. A coluna CDN mostra a mediana dos três hosts.

---

## 5. `geo.rs`: de onde o DNS busca os nomes

`whoami.akamai.net` é um nome especial: o servidor autoritativo da Akamai responde **com o IP de quem perguntou**. Como quem pergunta à Akamai é o servidor do seu DNS (e não você), a resposta é o **IP de saída do DNS**. Com ele, `geo.rs` descobre a cidade:

```rust
    let found = from_ipinfo(ip).or_else(|| from_ipwho(ip));
```

Tenta `ipinfo.io`; se falhar, `ipwho.is`. Ambos são gratuitos, por HTTPS (`https_only(true)`) e sem chave. O resultado vai para um cache em memória (`static CACHE: Mutex<Option<HashMap<…>>>`), então o mesmo IP não é consultado duas vezes enquanto o app está aberto. IPs privados (como o do roteador) nem são consultados. A resposta é lida com limite de 64 KB (`take(64 * 1024)`), para uma API com defeito não encher a memória.

---

## 6. `ipc.rs`: o protocolo entre app e serviço

Cada pedido é **uma linha** de texto com campos separados por TAB:

```
APPLY	Ethernet	4	9.9.9.9	149.112.112.112
RESTORE	Ethernet
FLUSH
UPDATE_NOW
```

```rust
        match f.as_slice() {
            ["PING"] => Ok(Request::Ping),
            ["FLUSH"] => Ok(Request::Flush),
```

`f.as_slice()` transforma a lista de campos numa fatia, e o `match` compara o **formato inteiro**: `["RESTORE", adapter]` só casa se houver exatamente 2 campos e o primeiro for `RESTORE`. Qualquer outra coisa cai em `_ => Err("unknown request")`. Não existe comando genérico: o serviço só sabe fazer o que está listado.

A validação é feita na **chegada ao serviço**, nunca confiando no app:

```rust
fn parse_ip(s: &str, ipv6: bool) -> Result<IpAddr, String> {
    let ip: IpAddr = s.trim().parse().map_err(|_| format!("{s:?} is not an IP address"))?;
```

O endereço é convertido para o tipo `IpAddr`. Se `"9.9.9.9 & calc"` chegar, a conversão falha e o pedido morre ali. Depois de convertido, o IP só pode virar texto de novo como um IP válido, e nunca leva junto nada além disso.

---

## 7. `service.rs`: o serviço do Windows

```rust
define_windows_service!(ffi_service_main, service_main);
```

A macro gera a função "de entrada" no formato que o Windows exige (convenção de chamada C) e a liga a `service_main`, escrita em Rust normal.

`service_main` registra o **handler**, a função que o Windows chama para parar, desligar ou consultar o serviço, avisa "estou rodando", liga o atualizador em segundo plano e entra no laço do pipe.

### 7.1 O pipe e quem pode falar com ele

```rust
    let sddl: Vec<u16> = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)\0".encode_utf16().collect();
```

SDDL é a linguagem de permissões do Windows:

| Trecho | Significado |
|---|---|
| `D:` | lista de permissões (DACL) |
| `P` | protegida: não herda permissões do pai |
| `(A;;GA;;;SY)` | **A**llow, **G**eneric **A**ll para o **SY**stem |
| `(A;;GA;;;BA)` | acesso total para **B**uilt-in **A**dministrators |
| `(A;;GRGW;;;IU)` | leitura e escrita para **I**nteractive **U**sers, quem está logado nesta máquina |

`encode_utf16()` e o `\0` final existem porque as APIs `...W` do Windows esperam texto UTF-16 terminado em zero.

```rust
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
```

`PIPE_REJECT_REMOTE_CLIENTS` recusa conexões vindas de outra máquina pela rede (pipes do Windows podem ser acessados remotamente via SMB). `PIPE_WAIT` faz `ConnectNamedPipe` bloquear até alguém conectar.

```rust
        let file = std::fs::File::from_raw_handle(h as _);
```

Embrulha o handle do Windows num `File` do Rust. A partir daí ele é lido e escrito como um arquivo comum, e é **fechado automaticamente** quando a variável sai de escopo, sem risco de vazar handles.

### 7.2 Tratando um pedido

```rust
    let read = (&mut reader).take(ipc::MAX_LINE as u64 + 2).read_line(&mut line);
```

`take(...)` limita quantos bytes podem ser lidos: um cliente mal-intencionado não consegue mandar uma linha gigante para esgotar a memória do serviço.

### 7.3 Por que parar com `process::exit`

O laço do pipe fica parado dentro de `ConnectNamedPipe` esperando um cliente, e não há como "acordá-lo" de forma limpa. Por isso, ao receber o pedido de parada, o handler avisa o Windows que parou e encerra o processo. É seguro porque o serviço não guarda estado em memória.

### 7.4 O lado do app

```rust
pub fn perform(req: &Request) -> Result<String, String> {
    match call(req) {
        Ok(msg) => Ok(msg),
        Err(Some(e)) => Err(e),
        Err(None) if sys::is_elevated() => sys::execute(req),
```

`call` devolve `Err(None)` quando o pipe não existe, ou seja, o serviço não está instalado. Nesse caso, se o app estiver rodando como administrador (modo portátil), ele executa sozinho; se não estiver, explica como instalar.

---

## 8. `sys.rs` e `netcfg.rs`: mexendo na rede

### 8.1 Executando comandos com segurança

```rust
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
```

O `netsh.exe` e o `ipconfig.exe` são chamados pelo **caminho completo** em `C:\Windows\System32`, e os argumentos vão como lista, sem passar por `cmd.exe`. Assim nenhum caractere especial vira comando, e um `netsh.exe` falso colocado em outra pasta do `PATH` não é executado. Isso importa porque o serviço roda como SYSTEM.

O adaptador é passado pelo **índice numérico** da interface (por exemplo `4`), não pelo nome.

### 8.2 Aplicar é "tudo ou nada"

```rust
    let before = guid.map(|g| crate::netcfg::static_servers(g, ipv6));
    let result = set_servers(idx, ipv6, want).and_then(|()| match guid {
```

1. Lê do registro os servidores atuais (`before`).
2. Aplica os novos (`set_servers`: um `set` para o primário e um `add` para cada servidor seguinte).
3. Lê de novo e compara com o que foi pedido.
4. Se qualquer passo falhar, chama `set_servers` com `before` e volta exatamente ao estado anterior (lista vazia significa "automático").

### 8.3 Lendo a configuração no registro

`netcfg.rs` converte o índice da interface no **GUID** do adaptador com duas funções da API IP Helper do Windows (`ConvertInterfaceIndexToLuid` e `ConvertInterfaceLuidToGuid`) e lê:

| Valor em `HKLM\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\{GUID}` | Uso |
|---|---|
| `NameServer` | servidores fixos; vazio = automático |
| `DhcpNameServer` | servidores entregues pelo roteador (o "Your provider") |
| `Domain` / `DhcpDomain` | domínio local, para o aviso de nomes locais |

Ler o registro é mais confiável que interpretar a saída do `netsh`, que muda conforme o idioma do Windows.

---

## 9. `update.rs` e `updater.rs`: atualização assinada

### 9.1 Cadeia de confiança

1. A build do GitHub Actions gera `SHA256SUMS.txt` com o hash de cada arquivo.
2. Ela assina esse arquivo com uma **chave privada Ed25519** guardada como secret do GitHub. O resultado é `SHA256SUMS.txt.sig`.
3. O app traz embutida a **chave pública** (`update-key.pub`, via `include_str!`, que copia o arquivo para dentro do executável na compilação).

```rust
pub fn download_verified(r: &Release, dir: &Path, o: &Overrides) -> Result<PathBuf, String> {
    if r.version <= current_version() {
        return Err("not newer than the installed version".into());
    }
    let agent = agent();
    let sums = get(&agent, &r.sums_url, MAX_SMALL)?;
    let sig = get(&agent, &r.sig_url, MAX_SMALL)?;
    let key = o.public_key_hex.as_deref().unwrap_or(PUBLIC_KEY_HEX);
    verify_signature(&sums, &String::from_utf8_lossy(&sig), key)?;
    let sums = String::from_utf8_lossy(&sums);
    let expected = hash_for(&sums, &r.installer_name).ok_or("installer missing from the signed hash list")?;
    let installer = get(&agent, &r.installer_url, MAX_INSTALLER)?;
    if sha256_hex(&installer) != expected {
        return Err("installer does not match the signed hash".into());
    }
```

A ordem importa:
1. **Versão mais nova**, para impedir que uma versão antiga e vulnerável seja reaplicada.
2. **Assinatura da lista de hashes**, antes de baixar o instalador.
3. **Hash do instalador** conferido contra a lista assinada.

Se qualquer etapa falhar, o `?` encerra e nada é gravado. `verify_strict` é a versão rigorosa da verificação Ed25519, que rejeita assinaturas "maleáveis".

### 9.2 Instalando sem UAC e reabrindo a bandeja

O instalador é salvo em `C:\Program Files\DNS Switcher\updates`, onde só administradores gravam, e executado pelo serviço em modo silencioso com `/FROMSERVICE`. O instalador para o serviço, troca os arquivos e o religa.

Antes de instalar, `tray_running()` percorre a lista de processos (API ToolHelp) para saber se o app estava aberto. Se estava, grava um arquivo-marcador. O serviço novo, ao subir, vê o marcador e reabre o app **na sessão do usuário**:

```rust
        let session = WTSGetActiveConsoleSessionId();
```

Um serviço roda na "sessão 0", invisível. Para abrir uma janela para você, ele pega a sessão do usuário logado (`WTSGetActiveConsoleSessionId`), obtém o token desse usuário (`WTSQueryUserToken`) e cria o processo com ele (`CreateProcessAsUserW`), na área de trabalho `winsta0\default`. O app reaberto roda **como você**, não como SYSTEM.

---

## 10. `main.rs` e `tray.rs`: a interface

### 10.1 Interface "immediate mode" (egui)

Em frameworks tradicionais você cria botões uma vez e registra callbacks. No egui, a função `update` é chamada a cada quadro e **redesenha tudo**; o clique é verificado na hora:

```
if ui.button("Find fastest").clicked() { self.start_test(true); }
```

O estado fica todo no struct `App`. Desenhar é só ler esse estado.

### 10.2 Testando sem travar a janela

```rust
        let queue: Vec<(usize, String)> = servers.into_iter().enumerate().collect();
        let queue = std::sync::Arc::new(std::sync::Mutex::new(queue));
        for _ in 0..PARALLEL_PROBES.min(self.results.len()) {
            let (tx, queue, gen) = (self.tx.clone(), queue.clone(), self.test_gen);
            thread::spawn(move || {
                while let Some((i, server)) = queue.lock().ok().and_then(|mut q| q.pop()) {
                    if tx.send(Msg::TestResult(gen, i, probe::probe(&server))).is_err() {
                        break;
                    }
                }
            });
        }
```

É um **pool de 6 threads** consumindo uma fila compartilhada: cada thread pega o próximo servidor (`q.pop()` sob o `Mutex`), mede e envia o resultado pelo canal com o **índice** `i`. Medir todos ao mesmo tempo inundava o roteador e gerava perda de pacote falsa, por isso o limite de 6.

`gen` é a "geração" do teste. Se você trocar de grupo no meio de um teste, a geração muda, e os resultados atrasados do teste antigo são ignorados:

```rust
                    if gen != self.test_gen {
                        continue;
                    }
```

### 10.3 Bandeja

O `tray-icon` cria o ícone e o menu. Os cliques no menu chegam pela thread da interface, mas o trabalho (aplicar DNS, medir) vai para outra thread. Essas threads não podem mexer no menu (objetos de interface do Windows pertencem à thread que os criou), então deixam o resultado numa variável global (`PENDING`), e um timer do Windows (`SetTimer`) na thread da interface copia a mensagem para o menu e o tooltip a cada 500 ms. Isso funciona mesmo com a janela escondida.

"Iniciar com o Windows" grava `"…\dns_switcher.exe" --tray` em `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, uma chave do próprio usuário que não exige admin.

---

## 11. Build, instalador e CI

**`build.rs`** roda antes da compilação e embute no `.exe` o ícone, as informações de versão (o que aparece em Propriedades → Detalhes) e o **manifesto** `asInvoker`, que diz ao Windows para não pedir administrador.

**`.cargo/config.toml`** liga `+crt-static`: o runtime C da Microsoft vai **dentro** do executável. Sem isso, o app dependeria do `VCRUNTIME140.dll` e não abriria em PCs sem o Visual C++ instalado.

**`installer/dns-switcher.iss`** (Inno Setup): copia os arquivos, registra o serviço com `sc.exe create` (com o caminho **entre aspas**, para evitar a falha conhecida como "unquoted service path"), configura reinício automático em caso de falha e cria a entrada de inicialização **como o usuário que rodou o instalador**, não como o administrador que aprovou o UAC.

**`.github/workflows/release.yml`**: ao criar uma tag `vX.Y.Z`, o GitHub compila, roda os testes, gera o instalador, calcula os hashes, assina a lista com a chave do atualizador, cria a **atestação de procedência** (que qualquer um verifica com `gh attestation verify`) e monta a release como rascunho. As actions de terceiros são fixadas pelo hash do commit, não pela tag, porque uma tag pode ser movida para outro código.

**`tests/live_resolvers.rs`** mede todos os endereços da lista e falha se algum parar de responder:

```
cargo test --release --test live_resolvers -- --ignored --nocapture
```

---

## 12. Resumo das defesas de segurança

| Risco | Defesa | Onde |
|---|---|---|
| Resposta DNS falsa | socket "conectado", ID aleatório, bit QR | `probe.rs` |
| Pacote DNS malformado | toda leitura com `get(..)?`, sem seguir ponteiros | `probe.rs` |
| Outro usuário ou outra máquina dando ordens ao serviço | ACL do pipe e `PIPE_REJECT_REMOTE_CLIENTS` | `service.rs` |
| Injeção de comando | lista fixa de comandos, IP convertido para tipo, adaptador por índice, sem shell, caminho absoluto | `ipc.rs`, `sys.rs` |
| Mensagem gigante | `take(MAX_LINE)` | `service.rs` |
| Configuração pela metade | aplicar tudo ou nada, com rollback | `sys.rs` |
| Atualização adulterada | assinatura Ed25519, hash, só versão mais nova, só HTTPS | `update.rs` |
| Troca do instalador antes de executar | pasta onde só administrador grava | `updater.rs` |
| Caminho de serviço sequestrável | caminho entre aspas | instalador |
| Build adulterada | build pública no GitHub Actions com atestação, actions fixadas por hash | workflow |
