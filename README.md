# Conchy Config

Настройки Conchy OS можно менять из командной строки, из интерфейса Shell или прямо в файлах KDL. Служба `org.conchy.Config` следит за изменениями и уведомляет приложения через D-Bus.

[Conchy OS](https://github.com/conchy-os/conchy-os) · [Оболочка](https://github.com/conchy-os/conchy-shell) · [Сеанс](https://github.com/conchy-os/conchy-session) · [Файлы](https://github.com/conchy-os/conchy-files)

## Посмотреть настройки

```sh
conchy-config get wm layout.gaps
conchy-config list files
conchy-config watch
```

Последняя команда выводит изменения по мере их появления. Для выхода нажмите **Ctrl+C**.

## Как устроены настройки

Служба читает настройки из нескольких слоёв. Пакеты поставляют базовые значения в `/usr/share/conchy/defaults/`, администратор может задать системные настройки в `/etc/conchy/`, а пользователь — свои в `~/.config/conchy/`. Приоритет у пользователя.

По умолчанию каталог пользователя определяется через `$XDG_CONFIG_HOME/conchy/` или `~/.config/conchy/`. Его можно переопределить ключом `-C`. При полной инициализации `conchy-config init`, `conchy-config daemon` и `ConfigStore::new` создают недостающие файлы.

| Канал и схема | Настройки |
| --- | --- |
| [`session.kdl`](src/schema/session.rs) | Запуск композитора, переменные окружения, автозагрузка и политики перезапуска служб |
| [`wm.kdl`](src/schema/wm.rs) | Мониторы, отступы, рамки, анимации и сочетания клавиш |
| [`shell.kdl`](src/schema/shell.rs) | Панель, док, меню приложений и окно настроек |
| [`terminal.kdl`](src/schema/terminal.rs) | Настройки терминала |
| [`files.kdl`](src/schema/files.rs) | Сортировка, предпросмотр, анализ места, терминал, значки и кеш |

[Портал](src/schema/appearance.rs) получает палитру из `theme.kdl`. Функция `appearance_from_theme_kdl` определяет светлую или тёмную тему по яркости `base16.base00`, а акцент берёт из `colors.accent` или `base16.base0d`. Для своих значений `color-scheme`, `accent`, `contrast` и `reduced-motion` используйте `appearance.kdl`. Тогда смена темы в Shell сохранит ваши переопределения.

### Изменения в реальном времени

1. **Уведомления через D-Bus (`org.conchy.Config`)**:
   - Объект: `/org/conchy/Config`.
   - Методы: `Get(channel, key)`, `Set(channel, key, value)`, `List(channel)`.
   - Сигнал: `PropertyChanged(channel, key, value)` для моментального обновления `conchy-shell`, `conchy-wm`, `conchy-files` и других компонентов без перезапуска.

2. **Изменения в редакторе и inotify**:
   - При изменении `*.kdl` в каталоге конфигурации (временные файлы с ведущей точкой вроде `.wm.tmp` игнорируются) демон сравнивает актуальные свойства со снимком в памяти и рассылает сигнал `PropertyChanged` для изменившихся ключей.
   - Демон объединяет события за 100 мс с момента первого изменения и перечитывает каналы в порядке их появления. Для Set и Reset сигнал отправляется сразу, а снимок обновляется по затронутому ключу.

3. **Сохранение комментариев и атомарная запись**:
   - При изменении настроек через GUI, D-Bus или CLI точечно обновляются целевые узлы KDL (`ast::{get_value, set_value, list_values}`), сохраняя комментарии и форматирование пользователя.
   - `ConfigStore::save_document` записывает документ во временный файл `.<channel>.tmp` в том же каталоге и выполняет атомарный `rename`.

## Использование CLI

### Глобальные параметры
- `-C, --config-dir <DIR>` — пользовательский каталог конфигурации вместо `$XDG_CONFIG_HOME/conchy` / `~/.config/conchy` / `/etc/conchy`.
- `-l, --log-level <LOG_LEVEL>` — уровень логирования (`trace`, `debug`, `info`, `warn`, `error`; также переменная `CONCHY_LOG`, по умолчанию `info`).

> **Примечание про `-C` и D-Bus:** команды `get` и `set` сначала пытаются обратиться к активному D-Bus сервису `org.conchy.Config` на сессионной шине и переходят к прямому чтению/записи в каталог из `--config-dir` только если сервис недоступен. Команды `init`, `list` и `daemon` работают непосредственно с указанным `--config-dir`.

### Инициализация стандартных конфигов
```bash
conchy-config init
# Или в отдельном каталоге:
conchy-config -C "$(mktemp -d)" init
```

### Чтение параметров
```bash
conchy-config get wm layout.gaps
# 16

conchy-config get shell bar.size
# 32
```

### Изменение параметров (с мгновенным уведомлением через D-Bus)
```bash
conchy-config set wm layout.gaps 24
conchy-config set shell bar.position "bottom"
```

### Просмотр всех параметров канала
```bash
conchy-config list wm
conchy-config list session
conchy-config list files
```

### Мониторинг изменений в реальном времени
```bash
conchy-config watch
# Или с фильтром по каналу:
conchy-config watch wm
```

### Запуск D-Bus демона и Inotify-наблюдателя
```bash
conchy-config daemon
```
*(В Conchy OS демон автоматически запускается и контролируется супервизором `conchy-session`.)*

---

## Использование как библиотеки в Rust

Для разработчиков компонентов (`conchy-shell`, `conchy-wm`, `conchy-files`, `conchy-session`, `xdg-desktop-portal-conchy`):

```toml
[dependencies]
conchy-config = { git = "https://github.com/conchy-os/conchy-config.git" }
```

### `ConfigStore::open` + `ensure_channel` vs `ConfigStore::new` + `ensure_defaults`

- **`ConfigStore::new(custom_dir)`** (вызывает **`ensure_defaults()`**) — создаёт каталог конфигурации (если его нет) и записывает файлы по умолчанию для **всех** каналов (`session.kdl`, `wm.kdl`, `shell.kdl`, `files.kdl`, `terminal.kdl`). Подходит для `conchy-config init` и `conchy-config daemon`.
- **`ConfigStore::open(custom_dir)`** — открывает путь к каталогу конфигурации, **ничего не создавая на диске**. В паре с **`ensure_channel(channel, content)`** используется отдельными приложениями (`conchy-files`, `conchy-shell` и т.д.), чтобы инициализировать только свой канал (если файл ещё отсутствует) и не создавать чужие конфиги:

```rust
use anyhow::Result;
use conchy_config::schema::default_files_kdl;
use conchy_config::{parse_files_config, ConfigStore};

fn load_files_settings() -> Result<()> {
    let store = ConfigStore::open(None);
    store.ensure_channel("files", default_files_kdl())?;

    let doc = store.load_document("files")?;
    let cfg = parse_files_config(&doc)?;
    println!("show_hidden = {}", cfg.show_hidden);
    Ok(())
}
```

### Разбор темы и внешнего вида (`appearance`)

```rust
use conchy_config::{appearance_from_theme_kdl, ColorScheme};

let appearance = appearance_from_theme_kdl(&theme_kdl, appearance_kdl.as_deref())?;
let portal_scheme = appearance.color_scheme.portal_value(); // 0 | 1 | 2
assert!(matches!(
    appearance.color_scheme,
    ColorScheme::NoPreference | ColorScheme::Dark | ColorScheme::Light
));
```

### Подписка на изменение настроек на лету

```rust
use conchy_config::bus::ConfigClient;
use futures_util::StreamExt;
use zbus::Connection;

let conn = Connection::session().await?;
let client = ConfigClient::new(&conn).await?;

let mut stream = client.receive_property_changed().await?;
while let Some(signal) = stream.next().await {
    if let Ok(args) = signal.args() {
        println!(
            "Настройка изменена: [{}] {} = {}",
            args.channel, args.key, args.value
        );
        if args.channel == "shell" && args.key == "bar.size" {
            // Перерисовать панель!
        }
    }
}
```

---

## Лицензия
GPL-3.0-or-later.
