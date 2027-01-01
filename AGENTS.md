# Publicação do OneDesk

Após concluir e verificar cada alteração pedida pelo usuário, faça o commit e o push para o GitHub.

Para entregar atualizações ao aplicativo, incremente a versão do OneDesk em `Cargo.toml` e `Cargo.lock` e publique a tag correspondente no formato `vX.Y.Z`. A tag aciona o workflow de release do Windows, que publica os arquivos usados pelo atualizador. Confira o resultado no GitHub Releases.

# Design do OneDesk

Use [UI UX Pro Max](https://github.com/nextlevelbuilder/ui-ux-pro-max-skill) em mudanças de interface no Windows e no Android. Consulte [o sistema de design do OneDesk](design-system/onedesk/MASTER.md) e a skill upstream antes de propor ou revisar uma mudança. Use `--design-system` para novas telas e uma busca por domínio para mudanças pontuais. Valide as recomendações no fluxo e na plataforma do OneDesk.

Para mudanças de direção visual ou de navegação, apresente uma prévia e aguarde a aprovação antes de implementar.
