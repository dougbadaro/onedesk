# Sistema de design do OneDesk

## Processo

O OneDesk usa [UI UX Pro Max](https://github.com/nextlevelbuilder/ui-ux-pro-max-skill) como referência de design. A revisão usada na proposta inicial é [c5bf3c9](https://github.com/nextlevelbuilder/ui-ux-pro-max-skill/tree/c5bf3c9af7498dd38ffc0cf74b3c244208d42ea6). Execute a ferramenta a partir de uma cópia dessa revisão. Ela usa Python 3 e faz as buscas localmente.

```powershell
# Com $uiPro apontando para a raiz da cópia do repositório upstream
Set-Location $uiPro
git rev-parse HEAD
python src/ui-ux-pro-max/scripts/search.py "remote access desktop utility device management" --design-system -p OneDesk -f markdown
python src/ui-ux-pro-max/scripts/search.py "connection status loading error feedback" --domain ux -n 3
```

Use buscas específicas para a tarefa. Para implementação mobile, consulte a stack React Native para a tela inicial e aplique as convenções nativas do Android à sessão. No Windows, preserve os comportamentos da janela, do teclado e da bandeja. Registre aqui as decisões visuais aprovadas e descreva exceções por tela em `pages/`.

## Proposta em avaliação

- **Hierarquia.** Organizar o início em **Conectar a outro PC** e **Receber acesso**, com a lista de computadores salvos abaixo. Exibir o estado do PC local junto da ação **Copiar convite**.
- **Sessão.** Dar prioridade à tela remota. Identificar o computador e manter visíveis o estado do controle, o ajuste de escala e a ação de encerrar. No Android, preservar os controles de toque, teclado e menu da sessão.
- **Estilo.** Usar superfícies opacas, hierarquia tipográfica clara e profundidade discreta. A proposta adapta o índigo e o verde de estado sugeridos pela busca de sistema à identidade violeta do OneDesk. Usar Segoe UI no Windows e a fonte de sistema no Android.
- **Ações e estados.** Usar violeta como cor de ação principal, verde junto ao texto para disponibilidade e vermelho para ações destrutivas. Dar retorno ao copiar, conectar e falhar. Pedir confirmação ao revogar convites.
- **Acessibilidade.** Verificar contraste de texto de pelo menos 4,5:1, foco visível, ordem de navegação por teclado e alvos de toque de pelo menos 48 dp no Android. Respeitar alto contraste do sistema e preferências de movimento reduzido.

A consulta de sistema também trouxe orientações para páginas de marketing. As decisões desta proposta usam os resultados de hierarquia, contraste e feedback que se aplicam ao aplicativo de acesso remoto. Cores, espaçamentos e distribuição dos controles da prévia ficam em avaliação até a aprovação.
