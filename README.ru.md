<p align="center">
  <a href="https://github.com/perlyer/voxi">
    <img src="./.github/readme/logo.png" width="80" height="80" alt="Логотип Voxi" />
  </a>
</p>

<h1 align="center">Voxi</h1>

<p align="center">Приватный локальный рекордер созвонов, встроенная GGUF-транскрибация (Parakeet v3 / GigaAM v4 / Qwen3-ASR / Whisper), импорт аудио, умные скриншоты экрана и визуальная память встреч.</p>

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

**Voxi** без ботов и виртуальных аудиокабелей записывает созвоны в Zoom, Google Meet, Microsoft Teams, Discord и Telegram в две FLAC-дорожки (`You` / `Other`), импортирует и расшифровывает готовые аудио/видеофайлы, фиксирует важные моменты на экране без тяжёлой видеозаписи и расшифровывает речь **100% локально** через встроенный **универсальный GGUF-движок** (`transcribe-cpp` с Apple Metal — 15 моделей: Parakeet v3, GigaAM v4, Qwen3-ASR, Canary, Cohere, Whisper Turbo), а также legacy `whisper.cpp` и `sherpa-onnx`. Аудио, привязанные к репликам скриншоты, OCR-текст, поиск FTS5, Markdown-заметки, Ask Voxi 2.0, системная голосовая диктовка, диаризация спикеров и экспорт в **Obsidian** остаются только на вашем компьютере.

## Что внутри (v0.6.0)

- **Встроенный универсальный GGUF-движок (без внешних программ).** Поставляется со встроенным `transcribe-cpp` (Apple Metal на Apple Silicon, CPU везде) и 15 проверенными по SHA-256 моделями (`Parakeet TDT v3 / Ultra`, `GigaAM v4 / v3`, `Qwen3-ASR 0.6B / 1.7B`, `Canary 1B v2`, `Whisper Small / Medium / Large v3 Turbo`, `Cohere Transcribe 2 / Nano`, `SenseVoice Small`, `Moonshine Base`), поддержкой собственного `.gguf`-файла и автовыгрузкой модели из RAM/VRAM при простое. Legacy `whisper.cpp` и `sherpa-onnx` также доступны.
- **Импорт аудио и видео.** Расшифровывайте готовые записи (`.mp3`, `.m4a`, `.mp4`, `.wav`, `.flac`, `.ogg`, `.aiff`, `.aac`, `.mov`, а также `.webm`/`.opus` через локальный `ffmpeg` при наличии) по кнопке «Импорт аудио» или перетаскиванием файлов в окно.
- **Нативный захват звука и выбор микрофона на 3 ОС.** ScreenCaptureKit на macOS, WASAPI loopback на Windows (без виртуальных кабелей) и PipeWire / PulseAudio monitor на Linux с отказоустойчивым append-only FLAC-спулом. Выбор основного микрофона, отдельный микрофон при закрытой крышке MacBook и предупреждение для Bluetooth/AirPods.
- **Умный захват экрана без нагрузки на память и пост-выравнивание (опционально).** Вместо записи гигабайтов видео Voxi проверяет визуальный diff (`~58 КБ` в RAM) на частоте `0.5–1 Гц`, отсекает дубликаты и после расшифровки сам привязывает ключевые кадры к репликам и локальному **OCR** (`Apple Vision` / `Tesseract`) — настраивается прямо в 5-шаговом онбординге при первом запуске.
- **Галерея скриншотов, зум и редактор аннотаций (HUD).** Листайте кадры слайдером, приближайте (`100%–500%`) и перетаскивайте картинку, рисуйте стрелки, рамки, маркер, карандаш, текст и **необратимое замазывание/пикселизацию** перед копированием PNG или отправкой в Vision LLM. Пароли, окна «Инкогнито» и выбранные приложения автоматически исключаются.
- **Постобработка и хуки.** Опциональное удаление RU/EN слов-паразитов, улучшенный n-gram + fuzzy словарь терминов и исполняемые post-transcription хуки (`hooks/transcription`).
- **Двухдорожечный аудиоплеер, спикеры и фильтры.** Синхронное проигрывание `You` / `Other`, бело-оранжевая волна по спикерам, скорость `1×`–`2×`, кликабельные маркеры скриншотов на таймлайне, переименование спикера по клику и фильтры по участникам.
- **Прозрачные шаблоны ИИ, правила по проектам, встроенная настройка через ИИ и MCP (`Voxi --mcp`).** Отдельная вкладка **«Шаблоны»** с видимыми редактируемыми Markdown-шаблонами (`Саммари встречи`, `Таск-лист`, `Roadmap` или импорт любого `.md`-образца), **правилами по проектам** (автоопределение проекта по ключевым словам, запуск нужного набора шаблонов и автоэкспорт копий `.md` в папку проекта), встроенным помощником **«Настроить с ИИ»** с безопасным предпросмотром изменений и локальным stdio **MCP-сервером (`Voxi --mcp`)** для Cursor / Claude Desktop / Antigravity (API-ключи скрыты). Поддерживаются **Apple Intelligence** (macOS 26+), Ollama, LM Studio, облачные API и встроенный `llama-server`.
- **Ask Voxi 2.0, Markdown-заметки и экспорт в Obsidian.** Полнотекстовый поиск (`SQLite FTS5`) по речи, личным заметкам и OCR-тексту на экране, чат по встречам со скоупами/периодами и кликабельными ссылками `[MM:SS]`, живой блокнот с закладками во время звонка, пакетный разбор архива, системная диктовка Push-to-Talk, гибкая диаризация спикеров, брифы по локальному календарю, JSON-вебхуки и экспорт заметок со встроенными скриншотами в **Obsidian**.
- **Системный трей, настраиваемые глобальные шорткаты, автозапуск и очистка.** Переназначайте любые глобальные клавиши в Настройках → Клавиши, включайте автозапуск при входе, запуск свёрнутым (`--start-hidden`), CLI `--toggle-recording`, звуковые сигналы записи, автоочистку старых записей (`retention_days`) и автопроверку обновлений:
  - `⌘⇧0` / `Ctrl+Shift+0` — Начать / остановить запись *(переназначается)*
  - `⌘⇧9` / `Ctrl+Shift+9` — Быстрый скриншот *(переназначается)*
  - `⌘⇧8` / `Ctrl+Shift+8` — Скриншот и окно быстрой пометки (HUD) *(переназначается)*
  - `⌘⇧7` / `Ctrl+Shift+7` — Пауза / возобновление захвата экрана *(переназначается)*

<table>
  <tr>
    <td width="50%">
      <img src="./.github/readme/visuals.png" width="100%" alt="Вкладка «Экран» в Voxi со скриншотами, пометками и лентой кадров" />
      <p align="center"><sub><strong>Вкладка «Экран» и пометки</strong> — ключевые слайды с привязкой ко времени и лента кадров</sub></p>
    </td>
    <td width="50%">
      <img src="./.github/readme/settings.png" width="100%" alt="Настройки встроенного GGUF-движка Voxi с каталогом из 15 моделей и автовыгрузкой из RAM" />
      <p align="center"><sub><strong>Встроенный универсальный GGUF-движок</strong> — 15 моделей, свой .gguf и автовыгрузка из RAM</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <img src="./.github/readme/ask.png" width="100%" alt="Ask Voxi 2.0 — вопросы по всем созвонам со скоупами, периодами и кликабельными таймкодами" />
      <p align="center"><sub><strong>Ask Voxi 2.0 и пакетный ИИ</strong> — память по всем встречам со скоупами, датами и ссылками</sub></p>
    </td>
    <td width="50%">
      <img src="./.github/readme/recording.png" width="100%" alt="Экран записи созвона Voxi с живой волной, транскриптом и кнопками скриншота" />
      <p align="center"><sub><strong>Во время звонка</strong> — две дорожки звука, live-расшифровка и панель скриншотов</sub></p>
    </td>
  </tr>
</table>

## Установка

Скачайте сборку для вашей ОС в разделе [Releases](https://github.com/perlyer/voxi/releases/latest) (**ничего ставить в терминале не нужно ни на одной ОС — универсальный GGUF-движок уже встроен в Voxi**):

| ОС | Пакет | Движки распознавания |
|---|---|---|
| **macOS 15.0+** (Apple Silicon) | `.dmg` | Встроенный **Универсальный GGUF** (Apple Metal) + опционально `sherpa-onnx` / `whisper-cpp` |
| **Windows** (x64) | `.exe` / `.msi` | Встроенный **Универсальный GGUF** + загрузка в 1 клик `whisper.cpp` (CPU/CUDA) и `sherpa-onnx` |
| **Linux** (x64) | `.AppImage` | Встроенный **Универсальный GGUF** + загрузка `sherpa-onnx` и опционально `whisper-server` |

<a name="macos"></a>
### macOS 15.0+ (Apple Silicon)
1. Откройте `.dmg`, перенесите **Voxi.app** в «Программы». При первом запуске (сборка с ad-hoc подписью без платного Apple Developer ID) нажмите **Системные настройки → Конфиденциальность и безопасность → Открыть в любом случае** или выполните:
   ```bash
   xattr -dr com.apple.quarantine /Applications/Voxi.app
   ```
2. Пройдите 5-шаговый мастер установки: выдайте доступ к **Микрофону** и **Записи экрана**, выберите микрофон, скачайте GGUF-модель (например, **Parakeet TDT v3** или **GigaAM v4**) и при желании настройте захват экрана.
   *(Опционально: `brew install llama.cpp` для встроенного запуска локальных LLM; на macOS 26+ встроенный **Apple Intelligence** работает сразу.)*

<a name="windows"></a>
### Windows
1. Запустите установщик из [Releases](https://github.com/perlyer/voxi/releases/latest) (при появлении SmartScreen нажмите **Подробнее → Выполнить в любом случае**).
2. Скачайте модель речи в мастере установки или **Настройках → Речь и модели** — универсальный GGUF-движок работает из коробки. *(Требуются [VC++ Redistributable 2015–2022 x64](https://aka.ms/vs/17/release/vc_redist.x64.exe) и процессор с AVX.)*

<a name="linux"></a>
### Linux
1. Запустите `.AppImage` из [Releases](https://github.com/perlyer/voxi/releases/latest) и скачайте GGUF-модель прямо в **Настройках**.
2. Для автозахвата экрана на Linux поддерживаются `grim` (Wayland) или `gnome-screenshot` / `spectacle` / `scrot` (X11).

## Модели распознавания

| Модель | Движок | Размер | Для чего подходит |
|---|---|---|---|
| **Parakeet TDT 0.6B v3** | Встроенный GGUF | 705 МБ | Быстрая и точная мультиязычная (25 языков, RU + EN) |
| **Parakeet Ultra** | Встроенный GGUF | 705 МБ | Повышенная точность Parakeet 0.6B (25 языков) |
| **GigaAM v4 RNN-T** | Встроенный GGUF | 243 МБ | Новейший Сбер GigaAM v4 для русского и английского |
| **GigaAM v3 E2E RNN-T** | Встроенный GGUF / ONNX | ~230 МБ | Лучшее распознавание RU + пунктуация |
| **Qwen3-ASR 0.6B / 1.7B** | Встроенный GGUF | 811 МБ / 1.8 ГБ | Сильные мультиязычные модели (30 языков) |
| **Canary 1B v2** | Встроенный GGUF | 1,032 МБ | Высокая точность NVIDIA ASR (25 языков) |
| **Whisper Large v3 Turbo** | Встроенный GGUF / `whisper.cpp` | 845 МБ / 574 МБ | 99 языков с ускорением Metal / CUDA |
| **Cohere Transcribe 2 / Nano** | Встроенный GGUF | 1.9 ГБ / 620 МБ | Высокая точность на длинных записях (14–16 языков) |
| **SenseVoice Small / Moonshine Base** | Встроенный GGUF | 253 МБ / 159 МБ | Лёгкая CJK/мультиязычная и быстрая EN |
| **Своя модель `.gguf`** | Встроенный GGUF | Любой | Подключение любого локального GGUF-файла |

Все загружаемые модели распознавания и локальные GGUF-модели для встроенного `llama-server` проверяются по эталонным **SHA-256** хешам.

## Частые вопросы

- **Voxi подключается в созвон как бот?**  
  Нет. Приложение перехватывает микрофон и системный звук на уровне ОС (`ScreenCaptureKit`, `WASAPI loopback`, `PipeWire`), поэтому работает незаметно с Zoom, Google Meet, Microsoft Teams, Discord, Telegram и любым браузером.
- **Почему умная запись экрана почти не расходует память и место на диске?**  
  Voxi не пишет видеопоток. Во время звонка делаются редкие проверки (`0.5–1 Гц`) с мгновенным сравнением кадров по `58 КБ` luma-маске и отсечением повторов, а после пост-расшифровки ключевые кадры привязываются к репликам, тогда как остальные автоматически сжимаются в лёгкую ленту контекста (с автоочисткой по сроку хранения).
- **Как защищены пароли и личные окна при захвате экрана?**  
  Захват экрана выключен по умолчанию (opt-in), игнорирует окно самого Voxi, ставится на паузу в 1 клик или по `⌘⇧7`, автоматически пропускает менеджеры паролей (`1Password`, `Bitwarden`, `KeePassXC`) и окна приватного просмотра (`Incognito`, `InPrivate`), а на любом скриншоте можно необратимо замазать чувствительные данные.
- **Можно ли работать полностью офлайн без облачных ключей?**  
  Да. Распознавание речи (встроенный универсальный GGUF-движок — Parakeet v3, GigaAM v4, Qwen3-ASR, Whisper Turbo — а также legacy `whisper.cpp` и `sherpa-onnx`), локальный OCR (`Apple Vision` / `Tesseract`), поиск (SQLite FTS5) и ИИ-саммари (Apple Intelligence на macOS 26+, встроенный `llama-server`, Ollama или LM Studio) работают локально.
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
swift test --package-path native/macos-capture  # macOS

npm --prefix apps/desktop run tauri dev
```

## Лицензия

Исходный код распространяется по лицензии [MIT](./LICENSE).
