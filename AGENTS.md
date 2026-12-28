# Publicação do OneDesk

Após concluir e verificar cada alteração pedida pelo usuário, faça o commit e o push para o GitHub.

Para entregar atualizações ao aplicativo, incremente a versão do OneDesk em `Cargo.toml` e `Cargo.lock` e publique a tag correspondente no formato `vX.Y.Z`. A tag aciona o workflow de release do Windows, que publica os arquivos usados pelo atualizador. Confira o resultado no GitHub Releases.
