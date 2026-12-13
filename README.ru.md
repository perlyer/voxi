<p align="center">
  <a href="https://github.com/perlyer/voxi">
    <img src="./.github/readme/logo.png" width="80" height="80" alt="Логотип Voxi" />
  </a>
</p>

<h1 align="center">Voxi</h1>

<p align="center">Приватный локальный рекордер созвонов, офлайн-транскрибация (Whisper / GigaAM v3), умные скриншоты экрана и визуальная память встреч.</p>

<p align="center">
  <a href="https://github.com/perlyer/voxi/releases/latest"><strong>Скачать</strong></a> ·
  <a href="#macos">macOS</a> ·
  <a href="#windows">Windows</a> ·
  <a href="#linux">Linux</a> ·
  <a href="#частые-вопросы">FAQ</a> ·
  <a href="https://perlyer.github.io/voxi/">Сайт</a> ·
  <a href="README.md">English</a>
</p>

<p align="center">
  <a href="https://github.com/perlyer/voxi/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/perlyer/voxi/ci.yml?branch=main&style=flat-square&label=CI&color=2ea44f"></a>
  <a href="https://github.com/perlyer/voxi/releases"><img alt="Release" src="https://img.shields.io/github/v/release/perlyer/voxi?style=flat-square&label=Release&color=3b82f6"></a>
  <a href="./LICENSE"><img alt="License" src="https://img.shields.io/github/license/perlyer/voxi?style=flat-square&label=License&color=64748b"></a>
  <img alt="Platforms" src="https://img.shields.io/badge/Platform-macOS%20%7C%20Windows%20%7C%20Linux-ff6b00?style=flat-square">
</p>

<p align="center">
  <img src="./.github/readme/hero.png" width="100%" alt="Интерфейс Voxi с цветной волной спикеров, фильтрами и локальной расшифровкой" />
</p>

**Voxi** без ботов и виртуальных аудиокабелей записывает созвоны в Zoom, Google Meet, Microsoft Teams, Discord и Telegram в две FLAC-дорожки (`You` / `Other`), фиксирует важные моменты на экране без тяжёлой видеозаписи и расшифровывает речь **100% локально** через `whisper.cpp` или Сбер **GigaAM v3** (`sherpa-onnx`). Аудио, привязанные к репликам скриншоты, OCR-текст, поиск FTS5, саммари через локальную LLM, заметки в **Obsidian** и граф знаний остаются только на вашем компьютере.

## Что внутри (v0.4.0)

- **Нативный захват звука на 3 ОС.** ScreenCaptureKit на macOS, WASAPI loopback на Windows (без виртуальных кабелей) и PipeWire / PulseAudio monitor на Linux с отказоустойчивым append-only FLAC-спулом.
- **Умный захват экрана без нагрузки на память и пост-выравнивание (опционально).** Вместо записи гигабайтов видео Voxi проверяет визуальный diff (`~58 КБ` в RAM) на частоте `0.5–1 Гц`, отсекает дубликаты при возврате ко вкладкам/слайдам, а **после завершения расшифровки** сам отбирает ключевые кадры по речи (*«на экране»*, *«смотри сюда»*, *«вот этот график»*), активности голоса и локальному **OCR** (`Apple Vision` / `Tesseract`) — работает и в live-, и в **post-call** режиме.
- **Аннотации на скриншотах и замазывание (HUD + редактор).** Рисуйте стрелки, рамки, маркер, карандаш, текстовые пометки и **необратимое замазывание/пикселизацию** поверх скриншотов прямо во время звонка или в архиве, копируйте готовый PNG в буфер обмена или запрашивайте визуальное описание от Vision LLM. Пароли, менеджеры секретов, окна «Инкогнито» и выбранные приложения автоматически пропускаются.
- **Два локальных ASR-движка.** `whisper.cpp` (Apple Metal / NVIDIA CUDA / CPU) для 90+ языков и **GigaAM v3** (`RNN-T` / `CTC` через `sherpa-onnx`) с высоким качеством русской речи и автоматической пунктуацией.
- **Двухдорожечный аудиоплеер с визуальной шкалой.** Синхронное проигрывание `You` / `Other`, бело-оранжевая волна по спикерам, скорость `1×`–`2×`, кликабельные маркеры скриншотов прямо на таймлайне и шорткаты (`Space`, `←` / `→`).
- **Спикеры и фильтры.** Цветовое выделение собеседников, переименование спикера по клику с сохранением в Markdown/JSON/FTS5 и быстрый фильтр по участникам.
- **Опциональный ИИ-разбор и встроенный `llama-server`.** Структурированное саммари, кликабельные таймкоды `[MM:SS]`, список задач, учёт контекста слайдов с экрана и пресеты встреч (`Авто`, `Дейли`, `1-на-1`, `Клиент`, `Интервью`). Поддерживаются Ollama, LM Studio, облачные API и встроенный запуск `llama.cpp` со скачиванием GGUF (`Qwen3`, `Gemma 3`).
- **Спроси Voxi, Граф знаний и экспорт в Obsidian.** Полнотекстовый поиск (`SQLite FTS5`) по речи и распознанному OCR-тексту на экране, чат со ссылками `[MM:SS]`, интерактивный граф сущностей на Canvas, пакетный разбор архива и экспорт заметок со встроенными аннотированными скриншотами в **Obsidian**.
- **Автопроверка и автообновление (Настройки → Система).** Фоновая проверка релизов при запуске и каждые 6 часов с опциональным автообновлением (проверка по SHA-256), когда запись не активна.
- **Системный трей и глобальные шорткаты.** Быстрое управление записью и скриншотами из любого окна:
  - `⌘⇧0` / `Ctrl+Shift+0` — Начать / остановить запись
  - `⌘⇧9` / `Ctrl+Shift+9` — Быстрый скриншот (тихо, сразу закрепляется)
  - `⌘⇧8` / `Ctrl+Shift+8` — Скриншот и окно быстрой пометки (HUD)
  - `⌘⇧7` / `Ctrl+Shift+7` — Пауза / возобновление захвата экрана

<table>
  <tr>
    <td width="50%">
      <img src="./.github/readme/visuals.png" width="100%" alt="Вкладка «Экран» в Voxi со скриншотами, пометками и лентой кадров" />
      <p align="center"><sub><strong>Вкладка «Экран» и пометки</strong> — ключевые слайды с привязкой ко времени и лента кадров</sub></p>
    </td>
    <td width="50%">
      <img src="./.github/readme/settings.png" width="100%" alt="Настройки захвата экрана Voxi со списком исключений, OCR и приватностью" />
      <p align="center"><sub><strong>Настройки экрана и приватности</strong> — умный режим, чипсы исключений, OCR и кэш</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <img src="./.github/readme/graph.png" width="100%" alt="Интерактивный граф знаний со связями созвонов, проектов и людей" />
      <p align="center"><sub><strong>Граф знаний и пакетный ИИ</strong> — связи между встречами и массовый разбор архива</sub></p>
    </td>
    <td width="50%">
      <img src="./.github/readme/recording.png" width="100%" alt="Экран записи созвона Voxi с живой волной, транскриптом и кнопками скриншота" />
      <p align="center"><sub><strong>Во время звонка</strong> — две дорожки звука, live-расшифровка и панель скриншотов</sub></p>
    </td>
  </tr>
</table>

## Установка

Скачайте сборку для вашей ОС в разделе [Releases](https://github.com/perlyer/voxi/releases/latest) (**если использовать встроенный Сбер GigaAM v3 (`sherpa-onnx`), ничего ставить в терминале не нужно — движок и модель скачиваются в 1 клик прямо в Настройках**):

| ОС | Пакет | Движки распознавания |
|---|---|---|
| **macOS** (Apple Silicon) | `.dmg` | Встроенная загрузка `sherpa-onnx` (GigaAM v3) + опционально `brew install whisper-cpp` |
| **Windows** (x64) | `.exe` / `.msi` | Загрузка в 1 клик в Настройках (`whisper.cpp` CPU/CUDA + `sherpa-onnx`) |
| **Linux** (x64) | `.AppImage` | Встроенная загрузка `sherpa-onnx` (GigaAM v3) + опционально `whisper-server` в `PATH` |

<a name="macos"></a>
### macOS (Apple Silicon)
1. *(Опционально — пропустите, если используете встроенный GigaAM v3)* Установите `whisper.cpp` с поддержкой Metal:
   ```bash
   brew install whisper-cpp
   ```
   *(Для встроенного запуска локальных LLM можно также поставить `brew install llama.cpp`.)*
2. Откройте `.dmg`, перенесите **Voxi.app** в «Программы». При первом запуске (сборка с ad-hoc подписью без платного Apple Developer ID) нажмите **Системные настройки → Конфиденциальность и безопасность → Открыть в любом случае** или выполните:
   ```bash
   xattr -dr com.apple.quarantine /Applications/Voxi.app
   ```
3. Выдайте доступ к **Микрофону** и **Записи экрана и системного звука**, затем скачайте модель Whisper или GigaAM в **Настройках**. (Захват экрана по умолчанию выключен и включается в разделе **Настройки → Экран**.)

<a name="windows"></a>
### Windows
1. Запустите установщик из [Releases](https://github.com/perlyer/voxi/releases/latest) (при появлении SmartScreen нажмите **Подробнее → Выполнить в любом случае**).
2. Откройте **Настройки** в Voxi, скачайте движок `whisper.cpp` (**CPU** или **NVIDIA CUDA**) либо `sherpa-onnx` и выберите модель.
   *(Требуются [VC++ Redistributable 2015–2022 x64](https://aka.ms/vs/17/release/vc_redist.x64.exe) и процессор с AVX.)*

<a name="linux"></a>
### Linux
1. Запустите `.AppImage` из [Releases](https://github.com/perlyer/voxi/releases/latest) и загрузите `sherpa-onnx` (GigaAM v3) прямо в **Настройках** (либо поставьте `whisper-server` из `whisper.cpp` в `PATH`).
2. Для автозахвата экрана на Linux поддерживаются `grim` (Wayland) или `gnome-screenshot` / `spectacle` / `scrot` (X11).

## Модели распознавания

| Модель | Движок | Размер | Для чего подходит |
|---|---|---|---|
| **Base** | `whisper.cpp` | 148 МБ | Быстрая работа на любом CPU |
| **Small** | `whisper.cpp` | 488 МБ | Баланс скорости и точности |
| **Large v3 Turbo** | `whisper.cpp` | 574 МБ | Быстрая мультиязычная (Metal / CUDA) |
| **Podlodka Turbo RU** | `whisper.cpp` | 1,620 МБ | Русский файн-тюн Large v3 Turbo |
| **Large v3** | `whisper.cpp` | 3,095 МБ | Максимальный запас качества |
| **GigaAM v3 E2E RNN-T** | `sherpa-onnx` | ~225 МБ | Лучшее распознавание RU + пунктуация |
| **GigaAM v3 E2E CTC** | `sherpa-onnx` | ~220 МБ | Быстрая RU-модель с пунктуацией на CPU |

Все загружаемые модели и движки распознавания проверяются по эталонным **SHA-256** хешам.

## Частые вопросы

- **Voxi подключается в созвон как бот?**  
  Нет. Приложение перехватывает микрофон и системный звук на уровне ОС (`ScreenCaptureKit`, `WASAPI loopback`, `PipeWire`), поэтому работает незаметно с Zoom, Google Meet, Microsoft Teams, Discord, Telegram и любым браузером.
- **Почему умная запись экрана почти не расходует память и место на диске?**  
  Voxi не пишет видеопоток. Во время звонка делаются редкие проверки (`0.5–1 Гц`) с мгновенным сравнением кадров по `58 КБ` luma-маске и отсечением повторов, а после пост-расшифровки ключевые кадры привязываются к репликам, тогда как остальные автоматически сжимаются в лёгкую ленту контекста (с автоочисткой по сроку хранения).
- **Как защищены пароли и личные окна при захвате экрана?**  
  Захват экрана выключен по умолчанию (opt-in), игнорирует окно самого Voxi, ставится на паузу в 1 клик или по `⌘⇧7`, автоматически пропускает менеджеры паролей (`1Password`, `Bitwarden`, `KeePassXC`) и окна приватного просмотра (`Incognito`, `InPrivate`), а на любом скриншоте можно необратимо замазать чувствительные данные.
- **Можно ли работать полностью офлайн без облачных ключей?**  
  Да. Распознавание речи (`whisper.cpp`, `GigaAM v3`), локальный OCR (`Apple Vision` / `Tesseract`), поиск (SQLite FTS5) и ИИ-саммари (встроенный `llama-server`, Ollama или LM Studio) работают локально.
- **Как устроен экспорт в Obsidian?**  
  Voxi выгружает структурированные Markdown-заметки с итогами встречи, задачами, таймкодами `[MM:SS]`, встроенными аннотированными скриншотами и связями между людьми/проектами прямо в ваш Obsidian vault.
- **Почему macOS или Windows ругаются при первом запуске?**  
  Open-source сборки подписаны ad-hoc без платных сертификатов Apple Developer ID / EV. Для проверки целостности к каждому файлу приложены `.sha256` хеши.

## Разработка

```bash
npm --prefix apps/desktop ci
npm --prefix apps/desktop run typecheck
npm --prefix apps/desktop test -- --run
npm --prefix apps/desktop run build

cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

npm --prefix apps/desktop run tauri dev
```

## Лицензия

Исходный код распространяется по лицензии [MIT](./LICENSE).
