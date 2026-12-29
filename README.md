# OneDesk

Compartilhamento de tela entre dois PCs Windows, na rede local ou pela internet. O transmissor captura a saída de vídeo selecionada pelo DXGI e atende um visualizador por sessão. O visualizador apenas exibe a imagem. Para encerrar, feche a janela do visualizador ou pressione `Ctrl+C` no transmissor.

## Instalar no Windows x64

[Baixe o instalador OneDesk-Setup.exe](https://github.com/dougbadaro/onedesk/releases/latest/download/OneDesk-Setup.exe) em cada PC. Depois da instalação, abra o OneDesk pelo menu Iniciar.

O aplicativo instalado consulta novas versões ao abrir. No painel **Atualizações**, escolha **Baixar atualização** e acompanhe o progresso. Depois, use **Instalar e reiniciar** quando for conveniente. A instalação fica disponível após encerrar a sessão de compartilhamento ou visualização. O [executável portátil](https://github.com/dougbadaro/onedesk/releases/latest/download/OneDesk.exe) continua disponível para testes rápidos.

## Testar no celular ou tablet

O [APK OneDesk para Android](https://github.com/dougbadaro/onedesk/releases/latest/download/OneDesk-Android.apk) é um visualizador para aparelhos ARM de 64 bits com Android 8 ou superior. Inicie o compartilhamento no OneDesk para Windows e cole o convite completo no celular ou tablet. Depois do primeiro quadro, o aparelho guarda o convite protegido para **Reconectar**. O visualizador indica se a rota é direta ou passa por um relay.

No Android, a tela inicial oferece **Baixar** quando existe uma versão nova. Quando o arquivo estiver verificado, aparece **Instalar**. O Android pede confirmação. Na primeira instalação a partir do OneDesk, o sistema pode pedir autorização para essa origem.

O [workflow de iPhone e iPad](https://github.com/dougbadaro/onedesk/actions/workflows/ios-simulator.yml) gera um aplicativo para o simulador da Apple. A distribuição em dispositivos físicos precisa de assinatura Apple e de uma build no App Store Connect para o TestFlight.

O Windows fica na raiz e o app React Native para Android, iPhone e iPad fica em [mobile/](mobile/). Os dois reaproveitam o protocolo Rust da raiz. A tela mobile passa a duas colunas em janelas largas e mantém os mesmos tamanhos de texto e botões.

## Compilar

Com Rust 1.91 ou mais recente e uma toolchain Windows funcional, execute `cargo build --release --locked`. Use o mesmo `target\release\onedesk.exe` nos dois PCs. Na toolchain padrão do Rust para Windows, instale também as ferramentas de compilação C++ e o Windows SDK.

Cada tag no formato `vX.Y.Z` publica o instalador, o executável e os arquivos de atualização. Para empacotar localmente, use `scripts/package-windows.ps1 -Version X.Y.Z` com o `vpk` 1.2.161.

## Compartilhar pela internet

1. Abra o painel do OneDesk em ambos os PCs. No PC que vai transmitir, clique em **Iniciar compartilhamento**.
2. No primeiro pareamento, clique em **Copiar convite** e compartilhe o convite em particular com quem vai assistir. No outro PC, clique em **Colar**, informe um nome se quiser e escolha **Conectar e salvar**.
3. Nas próximas sessões, inicie o compartilhamento no transmissor e dê dois cliques no nome dele em **Computadores salvos** no visualizador.

No painel do transmissor, o compartilhamento continua ativo entre sessões, mesmo se o visualizador sair. Use **Encerrar sessão** no PC transmissor para interromper o compartilhamento. **Revogar convites anteriores** invalida os acessos já pareados com esse PC. A identidade do transmissor e os convites salvos são protegidos pela conta do Windows e mantidos ao atualizar o OneDesk.

A sessão é criptografada de ponta a ponta. Os novos convites do painel incluem endereços para tentar uma conexão direta. Quando a rede impede a rota direta, o Iroh usa os [relays públicos de teste](https://docs.iroh.computer/add-a-relay), sujeitos a disponibilidade e limites de tráfego. O modo internet usa JPEG. No tablet ou celular, toque no indicador de latência e abra **Qualidade** para escolher **Resposta rápida** (até 640 × 360), **Equilibrado** (até 960 × 540) ou **Mais nítido** (até 1280 × 720). O modo nativo usa as dimensões originais do PC, até 4096 pixels por lado e 4096 × 2160 pixels no total. Os comandos `OneDesk.exe host-online` e `OneDesk.exe view-online` continuam disponíveis para sessões avulsas.

## Compartilhar na rede local

1. No PC transmissor, execute `OneDesk.exe --menu` e escolha **1. Compartilhar minha tela**. Informe o IPv4 desse PC na rede local e pressione Enter para usar o caminho sugerido do certificado.
2. Copie o arquivo de certificado indicado no terminal para o outro PC por um meio confiável. Passe o código exibido pelo transmissor apenas para a pessoa autorizada a visualizar a tela. O código e o certificado são novos a cada execução do transmissor.
3. No segundo PC, execute `OneDesk.exe --menu` e escolha **2. Visualizar outro PC**. Informe o IPv4 do transmissor, o caminho do certificado copiado e o código da sessão. Se o Windows pedir acesso ao firewall, permita o aplicativo na rede privada em uso.

Para executar pelo PowerShell, substitua `192.168.1.10` pelo IPv4 do transmissor e use um novo nome de certificado a cada sessão:

```powershell
# No transmissor
.\OneDesk.exe host 192.168.1.10:47777 .\onedesk.der
# No visualizador, após copiar o certificado
.\OneDesk.exe view 192.168.1.10:47777 .\onedesk.der
```

Use `127.0.0.1` nos dois comandos para testar conexão e interface em um único PC. Nesse caso, mantenha o visualizador fora da área de teste para evitar o efeito de espelho.

## Testar a imagem nativa sem perdas

Atualize Windows e Android e reconecte. O Android solicita **Nativo sem perdas** por padrão. Toque em **Dados da sessão** ou no indicador de latência e abra **Imagem** para escolher o perfil ou alternar o zoom **1:1**. No zoom 1:1, arraste a imagem para ver outras partes da tela. O modo nativo preserva os valores RGB da captura e transmite regiões alteradas com LZ4 e verificação CRC. Conexões sem suporte ao modo nativo continuam usando JPEG.

No mesmo painel, abra **Modo teste → Iniciar teste**, use a sessão por até 60 segundos e volte a **Modo teste → Salvar CSV**. O arquivo contém métricas de quadros e de janelas de latência, sem imagens, convites ou endereços de rede. Rode `python scripts/analyze-diagnostic.py OneDesk-diagnostico.csv` para resumir integridade, tráfego, ritmo de quadros e tempos. A confirmação do quadro inclui a volta do tablet ao PC. Para avaliar o limite de 20 ms, compare sessões separadas na mesma rede e em redes diferentes, repetindo a mesma atividade.

## Medir a latência

Em sessões por convite, o visualizador Android ou Windows mostra em milissegundos o tempo entre a captura e a confirmação recebida pelo PC transmissor. O indicador mostra a média dos quadros recentes. No Android, toque no número para ver também o tempo de preparação da imagem e a estimativa de ida e volta da rede.

O transmissor imprime p50 e p95 em janelas de cerca de dois segundos de atividade. A amostra começa quando o DXGI entrega o quadro e termina quando o transmissor recebe a confirmação do visualizador, emitida depois de submeter o quadro à janela. Ela inclui compressão, envio, descompressão, submissão e o retorno da confirmação. A leitura não inclui a espera pela captura nem o tempo de atualização física do monitor. Com a tela parada, a captura pode deixar de produzir quadros e não haverá novas amostras.

Para medir tela a tela, alterne uma área da tela do transmissor entre duas cores e filme os dois monitores no mesmo enquadramento. A diferença entre os instantes em que a cor muda dá a estimativa visual. Registre resolução, taxa de atualização, tipo de rede e p50/p95. A meta de 20 ms ainda precisa ser validada.

Os dois modos mantêm um quadro em trânsito por vez. Na LAN, a conexão usa compressão LZ4 e TLS sobre TCP. Rode `cargo test --locked` para verificar os codecs, o pareamento e a transmissão em loopback. Em uma sessão Windows desbloqueada, `cargo test --locked --test live_capture -- --ignored --nocapture` verifica a captura e o envio de um quadro real localmente. `cargo test --locked --test internet -- --ignored --nocapture` testa o relay público com uma imagem sintética e as rotas diretas desativadas.
