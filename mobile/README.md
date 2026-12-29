# OneDesk mobile

O React Native implementa a tela inicial para celular e tablet. As telas nativas mostram os quadros do PC e permitem encerrar a sessão. O Android usa o mesmo pacote, armazenamento local protegido e assinatura do APK anterior.

## Desenvolvimento

Use Node 24 e Rust estável. Execute `npm ci` e `npm run typecheck` nesta pasta.

- **Android:** a build ARM64 usa Java 17, Gradle Wrapper, SDK Android 37 e NDK 28.2.13676358. Consulte os comandos de compilação e empacotamento no [workflow Android](../.github/workflows/release-windows.yml).

Para testar a sessão, use o convite gerado pelo painel do OneDesk para Windows. Depois de visualizar um quadro, encerre a sessão e confira a opção de reconexão com o mesmo PC.
