# OneDesk

Compartilhamento de tela entre dois PCs Windows, na rede local ou pela internet. O transmissor captura a saída de vídeo selecionada pelo DXGI e atende um visualizador por sessão. Nas conexões entre PCs Windows pelo painel, o convite dá acesso à tela, ao teclado e ao mouse. O Android funciona como visualizador.

## Instalar no Windows x64

Ao fechar a janela, o OneDesk continua disponível na bandeja do Windows. Clique no ícone da bandeja ou abra o OneDesk pelo menu Iniciar para voltar ao painel. Para encerrar de verdade e interromper o compartilhamento, use **Finalizar OneDesk** no menu da bandeja.

A versão instalada inicia em segundo plano quando você entra na sua conta do Windows. Você pode desativar ou reativar essa opção em **Iniciar com o Windows**, no menu da bandeja. Depois de reiniciar o PC, é preciso entrar na conta para que a sessão de desktop fique disponível.

[Baixe o instalador OneDesk-Setup.exe](https://github.com/dougbadaro/onedesk/releases/latest/download/OneDesk-Setup.exe) em cada PC. Depois da instalação, abra o OneDesk pelo menu Iniciar.

O aplicativo instalado consulta novas versões ao abrir. Abra **Menu → Atualizações**, escolha **Baixar atualização** e acompanhe o progresso. Use **Instalar e reiniciar** mesmo durante uma sessão. O OneDesk encerra as conexões, instala a atualização e volta a aceitar conexões ao reabrir. No outro PC, use **Reconectar** com o convite salvo. O [executável portátil](https://github.com/dougbadaro/onedesk/releases/latest/download/OneDesk.exe) continua disponível para testes rápidos.

O atualizador consulta o manifesto publicado diretamente nos arquivos da versão. Em caso de falha ou manifesto vazio, tenta a API do GitHub. **Atualizações → Diagnóstico** testa as duas fontes sem instalar nada e abre a pasta com `OneDesk-atualizacoes.log`. O log também registra as etapas de consulta, verificação do pacote e abertura do instalador quando acionadas normalmente.

## Testar no celular ou tablet

O [APK OneDesk para Android](https://github.com/dougbadaro/onedesk/releases/latest/download/OneDesk-Android.apk) é um visualizador para aparelhos ARM de 64 bits com Android 8 ou superior. Abra o OneDesk no Windows, copie o convite e cole-o no celular ou tablet. Depois do primeiro quadro, o aparelho guarda o convite protegido para **Reconectar**. O visualizador indica se a rota é direta ou passa por um relay.

No Android, a tela inicial oferece **Baixar** quando existe uma versão nova. Quando o arquivo estiver verificado, aparece **Instalar**. O Android pede confirmação. Na primeira instalação a partir do OneDesk, o sistema pode pedir autorização para essa origem.

O Windows fica na raiz e o app React Native para Android fica em [mobile/](mobile/). Os dois reaproveitam o protocolo Rust da raiz. A tela mobile passa a duas colunas em janelas largas e mantém os mesmos tamanhos de texto e botões.

## Compilar

Com Rust 1.91 ou mais recente e uma toolchain Windows funcional, execute `cargo build --release --locked`. Use o mesmo `target\release\onedesk.exe` nos dois PCs. Na toolchain padrão do Rust para Windows, instale também as ferramentas de compilação C++ e o Windows SDK.

Cada tag no formato `vX.Y.Z` publica o instalador, o executável e os arquivos de atualização. Para empacotar localmente, use `scripts/package-windows.ps1 -Version X.Y.Z` com o `vpk` 1.2.161.

## Compartilhar pela internet

1. Abra o OneDesk em ambos os PCs. O painel fica disponível para receber conexões assim que preparar o convite.
2. No primeiro pareamento, clique em **Convidar** e compartilhe o convite em particular com quem pode controlar este PC. Cole-o na barra superior do outro PC ou clique em **Colar e conectar**. A transmissão aparece na aba **Sessão** da mesma janela.
3. O OneDesk salva o computador após receber a primeira imagem. Para reconectar, abra **Início** e dê dois cliques no nome dele em **Computadores**. O painel permite voltar ao início com uma sessão aberta.

**Encerrar sessão** desconecta a transmissão atual. O PC volta a aguardar conexões enquanto o OneDesk estiver aberto, inclusive de aparelhos já pareados. **Revogar convites anteriores** derruba uma conexão recebida em andamento e exige um novo convite dos aparelhos pareados. Para deixar o PC indisponível, feche o OneDesk. A identidade do transmissor e os convites salvos são protegidos pela conta do Windows e mantidos ao atualizar o OneDesk.

A sessão é criptografada de ponta a ponta. Os novos convites do painel incluem endereços para tentar uma conexão direta. Quando a rede impede a rota direta, o Iroh usa os [relays públicos de teste](https://docs.iroh.computer/add-a-relay), sujeitos a disponibilidade e limites de tráfego. O modo internet usa JPEG. No tablet ou celular, toque no indicador de latência e abra **Qualidade** para escolher **Resposta rápida** (até 640 × 360), **Equilibrado** (até 960 × 540) ou **Mais nítido** (até 1280 × 720). O modo nativo usa as dimensões originais do PC, até 4096 pixels por lado e 4096 × 2160 pixels no total. Os comandos `OneDesk.exe host-online` e `OneDesk.exe view-online` continuam disponíveis para sessões avulsas.

## Controlar um PC Windows e medir a resposta

1. Conecte pelo painel com o convite do PC remoto. O visualizador Windows ativa teclado e mouse automaticamente. **F6** pausa ou retoma o controle.
2. Para o diagnóstico, abra **Alvo de teste** no transmissor. Pressione **F8** no visualizador e clique no centro do alvo colorido. Espere cada troca de cor antes de clicar novamente. Pressione **F8** para salvar antes dos 60 segundos e **F9** para abrir a pasta dos relatórios.

Ao atualizar para a v0.5.10, os convites que davam acesso apenas à visualização são substituídos uma vez. Para esses computadores, copie e salve o novo convite.

O relatório de vídeo continua registrando quadros, rota, integridade e latência. O arquivo com sufixo `.controle.csv` registra o tempo até a confirmação do comando, o processamento no transmissor e, para cliques no alvo em modo nativo, o tempo até o quadro de resposta ser enviado à janela do visualizador. O diagnóstico inclui cliques, rolagem, teclas e erros de confirmação, sem guardar quais teclas foram digitadas. Use `python scripts/analyze-diagnostic.py RELATORIO.csv` para ler o resumo. O tempo visual medido termina no envio do quadro à janela, antes da atualização física do monitor.

Com ambos os PCs atualizados, o mesmo clique no alvo também registra a fila de entrada do visualizador, o tempo entre o comando chegar ao PC remoto e a troca de cor ser capturada, e se a captura usou DXGI ou GDI. O trecho da captura até a janela é estimado a partir do tempo de ida e volta do controle, pois os relógios dos dois PCs são independentes. Se faltar a amostra correspondente da captura, o trecho estimado fica em branco e o tempo total continua disponível.

Quando o transmissor usa GDI, a pasta de diagnóstico **desse PC** contém `OneDesk-captura.log`, com a justificativa da transição de DXGI para GDI.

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

## Testar a imagem nativa sem perdas

Atualize Windows e Android e reconecte. O controle do PC é ativado ao conectar. No Android, deslize um dedo para mover o cursor e toque para clicar na posição atual dele. Mantenha o toque para usar o botão direito, toque duas vezes mantendo o segundo toque para arrastar e deslize com dois dedos para rolar. Toque no ícone de teclado para abrir ou ocultar o teclado virtual. O teclado físico do tablet também funciona durante o controle.

Com Windows e Android na versão 0.5.24 ou posterior, textos copiados no PC durante a sessão chegam à área de transferência do Android. Para copiar pelo tablet sem teclado físico, selecione o texto no PC e abra **Menu da sessão → Copiar seleção do PC**.

Com Windows e Android na versão 0.5.25 ou posterior, você também pode copiar texto no tablet e colar no PC. Volte ao OneDesk em até 90 segundos após trocar de aplicativo para continuar a sessão. No PC remoto, use **Ctrl+V** ou abra **Menu da sessão → Colar do tablet no PC**.

No Android, cada PC é salvo após receber o primeiro quadro. Em **Computadores recentes**, toque no cartão para reconectar ou use **Renomear** e **Remover** no computador escolhido.

O Android solicita **Nativo sem perdas** por padrão. No menu lateral, abra **Qualidade e tamanho da imagem** para escolher o perfil ou alternar o zoom **1:1**. No modo **Só visualizar**, arraste a imagem em 1:1 para ver outras partes da tela. O modo nativo preserva os valores RGB da captura e transmite regiões alteradas com LZ4 e verificação CRC. Conexões sem suporte ao modo nativo continuam usando JPEG.

No Android, abra **Modo teste → Iniciar teste**, use a sessão por até 60 segundos e volte a **Modo teste → Salvar CSV**. No Windows, conecte pelo convite e pressione **F8** na janela que recebe a imagem. Outro **F8** encerra a coleta antes dos 60 segundos. O CSV é salvo automaticamente e **F9** abre a pasta de relatórios.

O relatório contém métricas de quadros e de latência, sem imagens, convites ou endereços de rede. Rode `python scripts/analyze-diagnostic.py OneDesk-diagnostico.csv` para resumir integridade, tráfego, ritmo de quadros e tempos. A confirmação do quadro inclui a volta do visualizador ao PC transmissor. Para avaliar o limite de 20 ms, compare sessões separadas na mesma rede e em redes diferentes, repetindo a mesma atividade.

## Medir a latência

Em sessões por convite, o visualizador Android ou Windows mostra em milissegundos o tempo entre a captura e a confirmação recebida pelo PC transmissor. O indicador mostra a média dos quadros recentes. No Android, toque no número para ver também o tempo de preparação da imagem e a estimativa de ida e volta da rede.

O transmissor imprime p50 e p95 em janelas de cerca de dois segundos de atividade. A amostra começa quando o DXGI entrega o quadro e termina quando o transmissor recebe a confirmação do visualizador, emitida depois de submeter o quadro à janela. Ela inclui compressão, envio, descompressão, submissão e o retorno da confirmação. A leitura não inclui a espera pela captura nem o tempo de atualização física do monitor. Com a tela parada, a captura pode deixar de produzir quadros e não haverá novas amostras.

Para medir tela a tela, alterne uma área da tela do transmissor entre duas cores e filme os dois monitores no mesmo enquadramento. A diferença entre os instantes em que a cor muda dá a estimativa visual. Registre resolução, taxa de atualização, tipo de rede e p50/p95. A meta de 20 ms ainda precisa ser validada.

Os dois modos mantêm um quadro em trânsito por vez. Na LAN, a conexão usa compressão LZ4 e TLS sobre TCP. Rode `cargo test --locked` para verificar os codecs, o pareamento e a transmissão em loopback. Em uma sessão Windows desbloqueada, `cargo test --locked --test live_capture -- --ignored --nocapture` verifica a captura e o envio de um quadro real localmente. `cargo test --locked --test internet -- --ignored --nocapture` testa o relay público com uma imagem sintética e as rotas diretas desativadas.
