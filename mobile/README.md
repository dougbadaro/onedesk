# OneDesk mobile

O React Native implementa a tela inicial para celular e tablet. As telas nativas mostram os quadros do PC e permitem encerrar a sessão. O Android usa o mesmo pacote, armazenamento local protegido e assinatura do APK anterior. No iPhone e no iPad, o convite salvo fica no Keychain.

## Desenvolvimento

Use Node 24 e Rust estável. Execute `npm ci` e `npm run typecheck` nesta pasta.

- **Android:** a build ARM64 usa Java 17, Gradle Wrapper, SDK Android 37 e NDK 28.2.13676358. Consulte os comandos de compilação e empacotamento no [workflow Android](../.github/workflows/release-windows.yml).
- **iPhone e iPad:** em um Mac, execute `pod install` em `ios/`. Na raiz do repositório, instale o alvo `aarch64-apple-ios-sim` com Rustup e execute `cargo build --locked --release -p onedesk-ios --target aarch64-apple-ios-sim`. Abra `ios/OneDesk.xcworkspace` a partir da pasta mobile e selecione um simulador. Para uma build Debug, inicie também o Metro com `npm start`.

O [workflow iOS](../.github/workflows/ios-simulator.yml) gera a versão de simulador em modo Release. Uma build para dispositivo físico usa o alvo Rust `aarch64-apple-ios` e a configuração de assinatura da equipe Apple.

Para testar a sessão, use o convite gerado pelo painel do OneDesk para Windows. Depois de visualizar um quadro, encerre a sessão e confira a opção de reconexão com o mesmo PC.
