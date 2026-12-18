# Разработка YaMusicBinder

## Сборка

Нужны Windows x64, Rust 1.88 или новее с Cargo и компилятор ресурсов Windows. Используйте один из вариантов.

| Цель Rust | Инструменты |
| --- | --- |
| `x86_64-pc-windows-msvc` | Visual Studio Build Tools с компонентами C++ и Windows SDK, включая `rc.exe`. |
| `x86_64-pc-windows-gnu` | `windres` в `PATH`, например из LLVM-MinGW. Для компоновки проект использует Rust LLD. |

Из корня проекта в PowerShell выполните

```powershell
cargo build --release --locked
.\target\release\YaMusicBinder.exe
```

Приложение использует обычный профиль текущего пользователя. Если другой экземпляр уже работает, повторный запуск откроет его настройки. Перед проверкой новой сборки завершите работающую через меню трея.

## Проверки перед отправкой изменений

Для проверки формата установите `rustfmt`, для статического анализа — `clippy`. Если используете rustup, их можно добавить командой `rustup component add rustfmt clippy`.

```powershell
cargo fmt --all -- --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --release
```

Обычный набор тестов не требует запущенной Яндекс Музыки. При изменении обработки сочетаний проверяйте конфликты, отмену и сохранение настроек. Если в профиле заданы только лайк и дизлайк, программа должна подобрать свободные сочетания для переключения треков. Дополнительные действия должны оставаться скрытыми и не занимать клавиши до добавления.

В GitHub Actions предусмотрен ручной запуск [проверки Windows](.github/workflows/check.yml). Он выполняет эти команды и проверяет сборку архива. Публикация файлов не предусмотрена.

## Тесты с графическим интерфейсом

Эти тесты запускаются отдельно в интерактивном сеансе Windows.

| Команда | Что проверяет |
| --- | --- |
| `cargo test --locked --release --bin YaMusicBinder render -- --ignored` | Создаёт PNG разных состояний окна со стандартными настройками в `artifacts`. |
| `cargo test --locked --release --bin YaMusicBinder repaint_keeps -- --ignored` | Проверяет цвет строки в момент смены подписи и границы перерисовки при записи сочетания, переключении и удалении действия. |
| `cargo test --locked --release --bin YaMusicBinder rapid_restore -- --ignored` | Проверяет фон и клавиши сразу после 20 быстрых восстановлений окна, а также его размер после изменения содержимого в свёрнутом состоянии. |
| `cargo test --locked --release --bin YaMusicBinder repeat_open -- --ignored --nocapture` | Сравнивает системные ресурсы до и после 100 циклов создания окна. |
| `cargo test --locked --release --test native -- --ignored --nocapture` | Читает имена, роли и доступность элементов через UI Automation. Откройте настройки YaMusicBinder перед тестом. |
| `cargo test --locked --release --lib probe -- --ignored --nocapture` | В запущенной Яндекс Музыке проверяет наличие четырёх исходных кнопок, выводит доступные команды и диапазоны ползунков. Воспроизведение и громкость остаются без изменений. |

Для следующих двух тестов нужен Electron. Первый проверяет все команды на двух вариантах скрытого плеера, второй проверяет быстрые нажатия громкости и перемотки. Аккаунт Яндекса не нужен. Укажите полный путь к `electron.exe`, освободите F19, F20, F23 и F24 и не меняйте активное окно во время теста.

```powershell
$env:YMB_ELECTRON = 'C:\Tools\electron\electron.exe'
cargo test --locked --release --test background hidden_controls -- --ignored --nocapture
cargo test --locked --release --bin YaMusicBinder rapid_adjustments -- --ignored --nocapture
```

Для проверки доступа к GitHub Releases выполните `cargo test --locked --release --bin YaMusicBinder latest_release_on_github -- --ignored`. Тест получает тег последнего стабильного релиза и проверяет формат версии.

## Подготовка архива

Перед выпуском сверьте версии в `Cargo.toml`, `resources.rc` и `src/app.manifest`. Если менялись зависимости, проверьте `Cargo.lock` и обновите `THIRD-PARTY-NOTICES.txt`. Для просмотра списка библиотек приложения используйте `cargo tree --locked --edges normal,no-proc-macro --prefix none --no-dedupe | Sort-Object -Unique`.

```powershell
.\scripts\package.ps1
```

Скрипт собирает EXE для текущей цели Windows x64, заменяет локальные пути при компиляции, проверяет версию и создаёт в `artifacts\release` архив и файл `.sha256`. В ZIP входят `YaMusicBinder.exe`, `LICENSE` и `THIRD-PARTY-NOTICES.txt`. Скрипт не загружает файлы на внешние сервисы.

Файлы внутри ZIP получают местную дату и время упаковки. При повторной сборке дата создания архива и файла `.sha256` обновляется. Контрольные суммы сборок в разное время могут отличаться. Чтобы сохранить предыдущую сборку, укажите другую папку, например `.\scripts\package.ps1 -OutputDirectory artifacts/preview`.

Для проверки архива сравните первый столбец файла `.sha256` с результатом команды

```powershell
Get-FileHash -Algorithm SHA256 .\artifacts\release\*-windows-x64.zip
```

## Сообщения об ошибках

Укажите версии Windows, Яндекс Музыки и YaMusicBinder, язык плеера, сочетание клавиш и шаги для воспроизведения. Уточните, было ли окно Музыки открыто, свёрнуто или скрыто в трее. Перед отправкой удалите из снимков и журналов имена пользователей, личные пути, токены и данные аккаунта.
