# Сборка

## Требования

- Windows 10/11 x64.
- Visual Studio Build Tools с MSVC C++ для цели Rust `x86_64-pc-windows-msvc`.
- Rust stable через [rustup](https://rustup.rs). Версия Rust мода закреплена в `asi/rust-toolchain.toml`.
- .NET SDK и .NET Framework 4.8 Developer Pack для Windows лаунчера и тестов.

При первой сборке Cargo скачает зависимости. В репозитории есть `Cargo.lock`, компиляция использует `--locked`.

## Воспроизвести релиз

Из PowerShell в корне репозитория:

```powershell
./tools/build_release.ps1
```

Скрипт запускает тесты мода, собирает `.asi` и лаунчер, проверяет сценарии установки, создаёт архивы и SHA-256 файл в `dist/release`.

## Команды по отдельности

```powershell
cd asi
cargo test --locked --release
cargo build --locked --release
cd ..
./tools/notices.ps1
dotnet build launcher/ZoomerRadio.csproj -c Release
dotnet build tests/LauncherTests.csproj -c Release
./tests/bin/Release/net48/LauncherTests.exe
```

Мод находится в `asi/target/release/zoomer_radio.dll`. Расширение `.dll` необходимо компилятору. Для загрузчика ASI файл переименовывается в `zoomer_radio.asi`. Готовые архивы появляются в `dist/release`.

## CI и релизы GitHub

Workflow `.github/workflows/build.yml` собирает и тестирует проект на Windows при push и pull request. Push версии `v*` дополнительно упаковывает лаунчер и мод и прикладывает ZIP архивы с SHA-256 к GitHub Release. Ручной запуск также доступен через GitHub Actions.

## Игровые тесты

Unit-тесты не запускают GTA VI. Проверка в игре требует сборку Xbox 1.0.2.1, подходящий runtime и загрузчик `.asi`. Некоторые Rust тесты с `ignored` помечены отдельно, так как требуют игру, геймпад, медиасессию или рабочий тестовый эфир.
