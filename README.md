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

O Windows fica na raiz e o app React Native para Android fica em [mobile/](mobile/). Os dois reaproveitam o protocolo Rust da raiz. No Android, toque no nome de um computador salvo para reconectar ou no menu ao lado para renomeá-lo ou removê-lo.

## Compilar

Com Rust 1.91 ou mais recente e uma toolchain Windows funcional, execute `cargo build --release --locked`. Use o mesmo `target\release\onedesk.exe` nos dois PCs. Na toolchain padrão do Rust para Windows, instale também as ferramentas de compilação C++ e o Windows SDK.

Cada tag no formato `vX.Y.Z` publica o instalador, o executável e os arquivos de atualização. Para empacotar localmente, use `scripts/package-windows.ps1 -Version X.Y.Z` com o `vpk` 1.2.161.

Para verificar os binários antes de disponibilizá-los, anote a tag com uma linha `Release-Draft: true`. O GitHub Actions prepara a release em rascunho para revisão.

## Compartilhar pela internet

1. Abra o OneDesk em ambos os PCs. O painel fica disponível para receber conexões assim que preparar o convite.
2. No primeiro pareamento, clique em **Convidar** e compartilhe o convite em particular com quem pode controlar este PC. Cole-o na barra superior do outro PC ou clique em **Colar e conectar**. A transmissão aparece na aba **Sessão** da mesma janela.
3. O OneDesk salva o computador após receber a primeira imagem. Para reconectar, abra **Início** e dê dois cliques no nome dele em **Computadores**. O painel permite voltar ao início com uma sessão aberta.

**Encerrar sessão** desconecta a transmissão atual. O PC volta a aguardar conexões enquanto o OneDesk estiver aberto, inclusive de aparelhos já pareados. **Revogar convites anteriores** derruba uma conexão recebida em andamento e exige um novo convite dos aparelhos pareados. Para deixar o PC indisponível, escolha **Finalizar OneDesk** na bandeja do Windows. A identidade do transmissor e os convites salvos são protegidos pela conta do Windows e mantidos ao atualizar o OneDesk.

A sessão é criptografada de ponta a ponta. Os novos convites do painel incluem endereços para tentar uma conexão direta. Quando a rede impede a rota direta, o Iroh usa os [relays públicos de teste](https://docs.iroh.computer/add-a-relay), sujeitos a disponibilidade e limites de tráfego. O modo internet usa JPEG. No tablet ou celular, abra **Menu da sessão → Qualidade e tamanho da imagem** para escolher **Resposta rápida** (até 640 × 360), **Equilibrado** (até 960 × 540) ou **Mais nítido** (até 1280 × 720). O modo nativo usa as dimensões originais do PC, até 4096 pixels por lado e 4096 × 2160 pixels no total. Os comandos `OneDesk.exe host-online` e `OneDesk.exe view-online` continuam disponíveis para sessões avulsas.

## Controlar um PC Windows

Clique na imagem da sessão para enviar ao PC remoto as teclas recebidas pela janela do OneDesk. A tecla **Windows** e atalhos de sistema, como **Alt+Tab**, ficam no PC local. Clique fora da imagem ou mude de janela para voltar ao teclado local. O botão de controle na barra da sessão pausa ou retoma o controle.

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

O Android solicita **Nativo sem perdas** por padrão. No menu lateral, abra **Qualidade e tamanho da imagem** para escolher o perfil ou alternar o zoom **1:1**. No modo **Só visualizar**, arraste a imagem em 1:1 para ver outras partes da tela. O modo nativo preserva os valores RGB da captura e transmite regiões alteradas com LZ4 e verificação CRC. Conexões sem suporte ao modo nativo continuam usando JPEG.
