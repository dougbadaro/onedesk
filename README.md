# OneDesk

Compartilhamento de tela entre dois PCs Windows, na rede local ou pela internet. O transmissor captura a saída de vídeo selecionada pelo DXGI e atende um visualizador por sessão. Nas conexões entre PCs Windows pelo painel, o convite dá acesso à tela, ao teclado e ao mouse. O Android funciona como visualizador.

## Instalar no Windows x64

O painel usa Microsoft Edge WebView2. O instalador e o atualizador verificam esse pré-requisito. A versão portátil abre o painel nativo de compatibilidade se o WebView2 estiver indisponível.

Ao fechar a janela, o OneDesk continua disponível na bandeja do Windows. Clique no ícone da bandeja ou abra o OneDesk pelo menu Iniciar para voltar ao painel. Para encerrar de verdade e interromper o compartilhamento, use **Finalizar OneDesk** no menu da bandeja.

A versão instalada inicia em segundo plano quando você entra na sua conta do Windows. Você pode desativar ou reativar essa opção em **Iniciar com o Windows**, no menu da bandeja. Depois de reiniciar o PC, é preciso entrar na conta para que a sessão de desktop fique disponível.

[Baixe o instalador OneDesk-Setup.exe](https://github.com/dougbadaro/onedesk/releases/latest/download/OneDesk-Setup.exe) em cada PC. Depois da instalação, abra o OneDesk pelo menu Iniciar.

O aplicativo instalado consulta novas versões ao abrir. Abra **Menu → Atualizações**, escolha **Baixar atualização** e acompanhe o progresso. Use **Instalar e reiniciar** mesmo durante uma sessão. O OneDesk encerra as conexões, instala a atualização e volta a aceitar conexões ao reabrir. No outro PC, use **Reconectar** com o convite salvo. O [executável portátil](https://github.com/dougbadaro/onedesk/releases/latest/download/OneDesk.exe) continua disponível para testes rápidos.

O atualizador consulta o manifesto publicado diretamente nos arquivos da versão. Em caso de falha ou manifesto vazio, tenta a API do GitHub. **Atualizações → Diagnóstico** testa as duas fontes sem instalar nada e abre a pasta com `OneDesk-atualizacoes.log`. O log também registra as etapas de consulta, verificação do pacote e abertura do instalador quando acionadas normalmente.

## Testar no celular ou tablet

O [APK OneDesk para Android](https://github.com/dougbadaro/onedesk/releases/latest/download/OneDesk-Android.apk) é um visualizador para aparelhos ARM de 64 bits com Android 8 ou superior. Abra o OneDesk no Windows, copie o convite e cole-o no celular ou tablet. Depois do primeiro quadro, o aparelho guarda o convite protegido para **Reconectar**. O visualizador indica se a rota é direta ou passa por um relay.

No Android, a tela inicial oferece **Baixar** quando existe uma versão nova. Quando o arquivo estiver verificado, aparece **Instalar**. O Android pede confirmação. Na primeira instalação a partir do OneDesk, o sistema pode pedir autorização para essa origem.

O Windows fica na raiz e o app React Native para Android fica em [mobile/](mobile/). Os dois reaproveitam o protocolo Rust da raiz. No Android, toque no nome de um computador salvo para reconectar ou no menu ao lado para renomeá-lo ou removê-lo.

## Compilar

Com Rust 1.92 ou mais recente e uma toolchain Windows funcional, execute `cargo build --release --locked`. Use o mesmo `target\release\onedesk.exe` nos dois PCs. Na toolchain padrão do Rust para Windows, instale também as ferramentas de compilação C++ e o Windows SDK.

Cada tag no formato `vX.Y.Z` publica o instalador, o executável e os arquivos de atualização. Para empacotar localmente, use `scripts/package-windows.ps1 -Version X.Y.Z` com o `vpk` 1.2.161.

Para verificar os binários antes de disponibilizá-los, anote a tag com uma linha `Release-Draft: true`. O GitHub Actions prepara a release em rascunho para revisão.

## Compartilhar pela internet

1. Abra o OneDesk em ambos os PCs. O painel fica disponível para receber conexões assim que preparar o convite.
2. No primeiro pareamento, clique em **Convidar** e compartilhe o convite em particular com quem pode controlar este PC. Cole-o na barra superior do outro PC ou clique em **Colar e conectar**. A transmissão aparece na aba **Sessão** da mesma janela.
3. O OneDesk salva o computador após receber a primeira imagem. Para reconectar, abra **Início** e dê dois cliques no nome dele em **Computadores**. O painel permite voltar ao início com uma sessão aberta.

**Encerrar sessão** desconecta a transmissão atual. O PC volta a aguardar conexões enquanto o OneDesk estiver aberto, inclusive de aparelhos já pareados. **Revogar convites anteriores** derruba uma conexão recebida em andamento e exige um novo convite dos aparelhos pareados. Para deixar o PC indisponível, escolha **Finalizar OneDesk** na bandeja do Windows. A identidade do transmissor e os convites salvos são protegidos pela conta do Windows e mantidos ao atualizar o OneDesk.

A sessão é criptografada de ponta a ponta. Os novos convites do painel incluem endereços para tentar uma conexão direta. Quando a rede impede a rota direta, o Iroh usa os [relays públicos de teste](https://docs.iroh.computer/add-a-relay), sujeitos a disponibilidade e limites de tráfego. O vídeo negocia o modo adaptativo entre versões compatíveis e mantém JPEG e o formato nativo para os demais dispositivos. O modo nativo usa as dimensões originais do PC, até 4096 pixels por lado e 4096 × 2160 pixels no total. Os comandos `OneDesk.exe host-online` e `OneDesk.exe view-online` continuam disponíveis para sessões avulsas.

## Controlar um PC Windows

Clique na imagem da sessão para encaminhar as teclas ao PC remoto, incluindo **Windows** e **Alt+Tab** enquanto a imagem estiver com foco e o controle estiver ativo. Clique fora da imagem ou pressione **F6** para liberar o teclado local. Atalhos protegidos pelo sistema, como **Ctrl+Alt+Del**, dependem dos mecanismos do Windows.

Computadores que ainda usam convites antigos de visualização precisam de um novo convite para habilitar o controle.

O transmissor precisa estar desbloqueado e com o monitor principal ativo. Em computadores com vários monitores, a imagem e o mouse remoto correspondem ao monitor principal. O controle usa as permissões normais do Windows para teclado e mouse, inclusive as restrições para aplicativos elevados.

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

## Usar o visualizador Android

Atualize Windows e Android e reconecte. O controle do PC é ativado ao conectar. No Android, deslize um dedo para mover o cursor e toque para clicar na posição atual dele. Mantenha o toque para usar o botão direito, toque duas vezes mantendo o segundo toque para arrastar e deslize com dois dedos para rolar. Toque no ícone de teclado para abrir ou ocultar o teclado virtual. O teclado físico do tablet também funciona durante o controle.

Com Windows e Android na versão 0.5.24 ou posterior, textos copiados no PC durante a sessão chegam à área de transferência do Android. Para copiar pelo tablet sem teclado físico, selecione o texto no PC e abra **Menu da sessão → Copiar seleção do PC**.

Com Windows e Android na versão 0.5.25 ou posterior, você também pode copiar texto no tablet e colar no PC. Volte ao OneDesk em até 90 segundos após trocar de aplicativo para continuar a sessão. No PC remoto, use **Ctrl+V** ou abra **Menu da sessão → Colar do tablet no PC**.

No Android, cada PC é salvo após receber o primeiro quadro. Em **Computadores recentes**, toque no cartão para reconectar ou use **Renomear** e **Remover** no computador escolhido.

O Android solicita vídeo adaptativo automaticamente. O modo nativo preserva os valores RGB da captura e transmite regiões alteradas com LZ4 e verificação CRC. Conexões sem suporte ao modo nativo continuam usando JPEG. Use o botão de três pontos para abrir ou fechar o teclado virtual ou encerrar a sessão.

## Latência de vídeo

A partir da versão 0.5.37 nas duas pontas, o transmissor compara amostras dos quadros para identificar movimento amplo. Desde a versão 0.5.39, o transmissor exige mudanças amplas sucessivas para iniciar o modo de movimento. Mudanças localizadas em repouso mantêm a resolução original mesmo com atraso alto. Durante o movimento pode usar H.264 de baixa latência em hardware, para dimensões pares de até 1920 × 1080, ou JPEG adaptado ao tempo de confirmação. A imagem volta ao formato sem perdas após cerca de 180 ms sem movimento amplo, mais o tempo de processamento e entrega do quadro completo. O vídeo usa um fluxo QUIC ordenado. As confirmações no Windows, após o primeiro quadro, indicam entrega do quadro decodificado à janela e podem anteceder a apresentação.

Na versão 0.5.41, as sessões nativas preservam os pixels originais enquanto um botão do mouse remoto estiver pressionado e por 550 ms após soltá-lo. Entre dois computadores Windows atualizados, o receptor anuncia que pode reutilizar blocos do quadro anterior. Durante o arraste, o transmissor busca um deslocamento comum e compara cada bloco inteiro. Só envia uma referência quando todos os pixels coincidem. O restante continua usando a compactação sem perdas, e o receptor verifica o quadro reconstruído por CRC32. Fora desse intervalo, o ajuste de qualidade desconta até 40 ms da estimativa de RTT da rota. Esse desconto só influencia a compressão. Os relatórios continuam registrando o tempo integral.

No Windows, a captura tenta Windows Graphics Capture (WGC) no monitor principal, depois DXGI e por último GDI. O Windows pode destacar o monitor com uma borda durante a captura por WGC. Se o marcador do diagnóstico ou o movimento de arraste ficar sem resposta por 90 ms, o transmissor tenta mudar de WGC para DXGI ou GDI na mesma sessão. A troca pode demorar mais que esse intervalo. O relatório de controle identifica o método usado em cada tentativa. A apresentação na aba usa Direct3D com alternativa GDI. No Android, o MediaCodec envia o vídeo para uma superfície e a imagem sem perdas usa um bitmap. A qualidade é automática.

Para uma distribuição com relay próprio, defina `ONEDESK_RELAY_URL` com a URL HTTPS de um relay Iroh confiável ao compilar ambos os aplicativos. Ele se soma aos servidores padrão. Não inclua credenciais na URL. O aplicativo não aceita servidores desconhecidos enviados em convites.

### Verificar desempenho

No Windows, atualize os dois PCs para a versão 0.5.43 ou posterior e reconecte. Com o controle ativo, clique em **Medir atraso** uma vez. Deixe a aba visível e o centro da tela remota livre. O botão **Cancelar teste** interrompe a coleta.

O OneDesk envia comandos pelo canal de controle e desenha um pequeno marcador no monitor principal remoto, sem simular cliques em aplicativos. Após três aquecimentos, tenta WGC, DXGI e GDI em blocos de oito tentativas. As duas primeiras de cada bloco dão tempo para a troca. A escolha considera a mediana superior, a segunda maior demora do desenho à captura e uma penalidade por amostras ausentes. São necessárias pelo menos quatro amostras do método solicitado para classificá-lo. Durante a calibração o limite de recuperação do WGC passa de 90 para 700 ms. Se um método não iniciar, a captura anterior pode continuar. O PC remoto registra erros de inicialização em `OneDesk-captura.log`.

Após três tentativas de estabilização, o teste faz 60 medições finais com intervalos variados. O cronômetro local vai da fila de controle até o envio do quadro para exibição. Cada amostra válida exige confirmação do comando, cor esperada e identificação do mesmo quadro na captura e na exibição. Três falhas consecutivas encerram o teste. A barra mostra média, mediana, p95 em milissegundos, contagem até 20 ms e total válido. Poucas amostras válidas podem distorcer o resultado.

Os arquivos ficam em `%LOCALAPPDATA%\OneDesk.DougBadaro-data\diagnosticos`. O CSV principal registra o vídeo e o arquivo `.controle.csv` registra cada tentativa. O analisador exclui aquecimento e respostas sem confirmação das estatísticas de tempo. O teste mede um estímulo visual pequeno. Aplicativos reais podem levar mais tempo para processar o clique e redes com RTT alto podem impedir uma média de 20 ms.

Com o OneDesk 0.5.42 nos dois PCs Windows, o diagnóstico também solicita o arquivo `.pipeline.csv`. Passe os três arquivos juntos a `python scripts/analyze-diagnostic.py`. A sequência permite relacionar os quadros. Os dados adicionais chegam por datagramas e podem ter lacunas. A aquisição inclui espera por atualização da tela, e o tempo de escrita inclui trabalho local. Evite somar esses valores ao RTT para estimar o atraso. Use o tempo de entrada até a resposta visual no arquivo de controle.

Na versão 0.5.43, o arquivo `.resumo.txt` reúne as medições de controle e transmissão da mesma rodada. Os tempos de captura desse resumo incluem o desenho do marcador. O diagnóstico desliga a antecipação visual do arraste. A imagem confirmada continua vindo do transmissor. Durante o arraste, o modo nativo reutiliza blocos idênticos de até 64 × 64 pixels e subdivide regiões mistas em blocos de 16 × 16. A GPU do visualizador pode atualizar só a região alterada se o quadro anterior estiver disponível.

Para testar arrastes rápidos com inversões de direção, use `cargo test --release --test native_screen rapid_drag_reversals -- --nocapture`. O teste compara 120 quadros sintéticos com e sem a dica de movimento do cursor. Ele confere os pixels reconstruídos e mede bytes, sem estimar atraso pela internet.

Para comparar capturas no próprio Windows, use `cargo test --release --bin onedesk compare_capture_backends -- --ignored --nocapture` com a sessão gráfica desbloqueada. O teste mostra o marcador e compara a captura local (1 = DXGI, 2 = GDI, 3 = WGC). Não inclui transporte, codificação ou apresentação no outro PC. Métodos indisponíveis são ignorados.

Para investigar cliques reais manualmente com o alvo de desenvolvimento, siga estas etapas.


- Em dois PCs Windows, inicie o OneDesk com `ONEDESK_INTERNAL_DIAGNOSTICS=1` no ambiente dos processos. No transmissor, execute também `OneDesk.exe --control-test-target` com essa variável.
- Na sessão do visualizador, pressione F8, clique repetidamente no centro do alvo e espere a cor mudar entre os cliques. Pressione F8 para concluir ou aguarde 60 segundos. F9 abre a pasta dos CSVs.
- Execute `python scripts/analyze-diagnostic.py caminho-do-relatorio.csv caminho-do-relatorio.controle.csv`. Compare rotas e métodos de captura separadamente. Verifique também as amostras sem resposta. A medição termina no envio à janela. Para medir o tempo até a atualização física da tela, use uma câmera de alta velocidade.
- O comando `cargo test --release --test native_screen latency_local_codec -- --ignored --nocapture` compara o formato nativo e a alternativa JPEG com imagens sintéticas em memória. Exclui captura, rede e apresentação. Use `cargo test --release --lib hardware_roundtrip -- --ignored --nocapture` para testar H.264 em um PC com suporte de hardware.
