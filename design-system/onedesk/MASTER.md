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

## Interface aprovada

- **Windows.** Manter a marca no canto esquerdo do cabeçalho, seguida de **Nova conexão** e da aba de sessão quando houver uma conexão. Colocar o campo de convite na barra abaixo. Centralizar **Este computador**, seu estado e **Convidar** acima dos filtros **Computadores** e **Favoritos**. Colocar atualização, revogação e modos de visualização no menu.
- **Sessão.** Dar prioridade à tela remota. Manter o nome do computador e a ação de fechar na aba, com controle e escala na barra abaixo. No Android, preservar os controles de toque, teclado e menu da sessão.
- **Android.** Usar a marca original com 22 dp no cabeçalho e ícones de 18 dp nos computadores salvos. Usar linhas compactas e agrupar **Renomear** e **Remover** no menu de cada computador.
- **Estilo e estados.** Aplicar superfícies de grafite opacas, tipografia de sistema e violeta na seleção e nas ações principais. Identificar em texto os estados de disponibilidade e conexão. Dar retorno ao copiar, conectar e falhar e pedir confirmação ao revogar convites.
- **Acessibilidade.** Verificar contraste de texto de pelo menos 4,5:1, foco visível, ordem de navegação por teclado e alvos de toque de pelo menos 48 dp no Android. Respeitar alto contraste do sistema e preferências de movimento reduzido.

As decisões aplicam as orientações de hierarquia, contraste, seleção visível e tamanho de alvos de toque do UI UX Pro Max aos fluxos de acesso remoto do OneDesk.
