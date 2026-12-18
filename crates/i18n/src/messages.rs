use super::Language;
use std::fmt::Display;

macro_rules! labels {
    ($($name:ident: $en:literal, $ru:literal;)*) => {
        $(
            pub fn $name() -> &'static str {
                match Language::current() {
                    Language::English => $en,
                    Language::Russian => $ru,
                }
            }
        )*

        #[cfg(test)]
        #[test]
        fn both_languages_have_every_label() {
            $(
                assert!(!$en.trim().is_empty() && !$ru.trim().is_empty(), stringify!($name));
            )*
        }
    };
}

macro_rules! messages {
    ($($name:ident($($arg:ident: $ty:ty),*): $en:literal, $ru:literal;)*) => {
        $(
            pub fn $name($($arg: $ty),*) -> String {
                match Language::current() {
                    Language::English => format!($en),
                    Language::Russian => format!($ru),
                }
            }
        )*
    };
}

labels! {
    input_stopped: "Input stopped. Check the session status.", "Ввод остановлен. Проверь состояние сеанса.";
    close_app: "Close Rusterm?", "Закрыть Rusterm?";
    close_app_detail: "All sessions and file transfers will end.", "Все сеансы и передачи файлов завершатся.";
    cancel: "Cancel", "Отмена";
    close: "Close", "Закрыть";
    end_session: "End this session?", "Завершить сеанс?";
    end_transfer: "The current file transfer will stop.", "Текущая передача файлов будет прервана.";
    end: "End session", "Завершить";
    close_tab: "Close tab", "Закрыть вкладку";
    palette: "Color palette", "Цветовая палитра";
    equipment: "Devices", "Оборудование";
    local: "Local", "Локальный";
    new_connection: "New connection (Ctrl+Shift+T)", "Новое подключение (Ctrl+Shift+T)";
    host_hint: "example.org or IP address", "example.org или IP";
    user_hint: "Username", "Имя пользователя";
    key_hint: "Private key path", "Путь к приватному ключу";
    secret_hint: "Not saved", "Не сохраняется";
    invalid_port: "Enter a port from 1 to 65535", "Порт должен быть числом от 1 до 65535";
    ssh_connection: "SSH connection", "SSH-подключение";
    server: "Server", "Сервер";
    port: "Port", "Порт";
    user: "Username", "Пользователь";
    manual_login: "Password or file", "Пароль или файл";
    agent_choose: "Select an agent key", "Выбери ключ агента";
    agent_loading: "Reading keys from the agent…", "Получаем ключи агента…";
    agent_empty: "No public keys. Add a key to the agent and refresh.", "Нет ключей. Добавь ключ в агент и обнови список.";
    agent_unavailable: "Cannot reach the SSH agent. Start it and try again.", "Агент SSH недоступен. Запусти его и повтори попытку.";
    agent_missing: "The saved key is missing. Refresh the list and choose a key.", "Сохранённый ключ недоступен. Обнови список и выбери ключ.";
    agent_declined: "The SSH agent could not sign the login request.", "Агент SSH не смог подписать запрос на вход.";
    agent_saved: "Saved fingerprint", "Сохранённый отпечаток";
    agent_search: "Find a fingerprint or algorithm", "Поиск по отпечатку или алгоритму";
    optional_key: "Private key (optional)", "Приватный ключ (необязательно)";
    private_key: "Private key", "Приватный ключ";
    choose_key: "Choose a key", "Выбрать ключ";
    password_or_passphrase: "Password or key passphrase", "Пароль или фраза ключа";
    amber: "Amber", "Янтарный";
    green: "Green", "Зелёный";
    blue: "Blue", "Синий";
    purple: "Purple", "Фиолетовый";
    red: "Red", "Красный";
    connect: "Connect", "Подключиться";
    key: "Key", "Ключ";
    password: "Password", "Пароль";
    servers: "Servers", "Серверы";
    saved_servers: "Saved", "Мои";
    favorites: "Favorites", "Избранное";
    recent: "Recent", "Недавние";
    new_server: "New connection", "Новое подключение";
    server_search: "Find a server, folder or tag", "Сервер, папка или тег";
    server_name: "Name", "Название";
    server_folder_hint: "Production/Databases", "Продакшен/Базы данных";
    server_tags: "Tags", "Теги";
    server_tags_hint: "Separate tags with commas", "Через запятую";
    server_color: "Color label", "Цвет метки";
    no_color: "No label", "Без метки";
    server_favorite: "Favorite", "В избранное";
    server_options: "Session options", "Параметры сеанса";
    server_general: "General", "Основное";
    server_keepalive: "Keepalive interval in seconds", "Интервал keepalive в секундах";
    server_keepalive_hint: "Enter 0 to turn off keepalive.", "Укажи 0, чтобы отключить keepalive.";
    invalid_keepalive: "Enter a whole number from 0 to 65535.", "Укажи целое число от 0 до 65535.";
    server_use_font: "Custom terminal font", "Свой шрифт терминала";
    server_use_default: "Use app settings", "Как в приложении";
    save_server: "Save server", "Сохранить сервер";
    edit_server: "Edit server", "Изменить сервер";
    duplicate_server: "Save a copy", "Сохранить копию";
    remove_server: "Remove", "Удалить";
    remove_server_prompt: "Remove this server from the saved list?", "Удалить сервер из сохранённых?";
    server_import: "Import OpenSSH or JSON", "Импорт OpenSSH или JSON";
    server_export: "Export all saved servers as JSON", "Экспорт всех сохранённых серверов в JSON";
    server_file_large: "The limit is 5,000 servers and 8 MiB per file.", "Один файл может содержать до 5 000 серверов и весить до 8 МиБ.";
    server_extension: "Choose a .json file.", "Выбери файл с расширением .json.";
    server_user_missing: "Enter a username in the SSH form for hosts without User, then import again.", "Для адресов без User укажи логин в форме SSH и повтори импорт.";
    server_file_invalid: "Choose an OpenSSH config or a Rusterm server list in UTF-8.", "Выбери конфиг OpenSSH или список серверов Rusterm в UTF-8.";
    server_import_changed: "The saved list changed. Reopen the file to review duplicates.", "Список изменился. Открой файл ещё раз, чтобы сверить повторы.";
    server_file_exists: "This file already exists. Choose a new name.", "Такой файл уже есть. Выбери другое имя.";
    server_preview: "Review servers", "Проверка серверов";
    server_import_note: "Keys and passwords stay out of the import. Verify host keys when you connect.", "Ключи и пароли не переносятся. Сверь ключи серверов при подключении.";
    server_export_note: "The file contains addresses, usernames and labels. Keep it private.", "В файле есть адреса, логины и метки. Храни его в закрытом месте.";
    server_check_all: "Select all", "Выбрать все";
    server_uncheck_all: "Clear selection", "Снять выбор";
    server_file_busy: "Working with the server list…", "Обработка списка серверов…";
    empty_servers: "Fill in the SSH form and choose Save server.", "Заполни форму SSH и нажми «Сохранить сервер».";
    no_servers: "No matching servers", "Нет подходящих серверов";
    server_star_hint: "Mark a saved server as a favorite to see it here.", "Добавь сохранённый сервер в избранное.";
    trust_host: "Trust this new server?", "Доверять новому серверу?";
    confirm_fingerprint: "Check this fingerprint with the server administrator before connecting.", "Сверь отпечаток ключа с администратором перед подключением.";
    saving: "Saving…", "Сохранение…";
    trust_connect: "Trust and connect", "Доверять и подключиться";
    paste_limit: "Paste up to 1 MiB of text", "Для вставки выбери текст до 1 МиБ";
    paste_control: "Paste blocked. Remove control characters from the text.", "Вставка заблокирована. Убери управляющие символы из текста.";
    paste_warning: "Line breaks can run commands immediately. Check the text and destination before pasting.", "Переносы строк могут сразу запустить команды. Перед вставкой проверь текст и адрес подключения.";
    paste_marks: "↵ marks a line break, ⇥ marks a tab", "↵ означает перенос строки, ⇥ означает табуляцию";
    copy_action: "Copy", "Копировать";
    paste_action: "Paste", "Вставить";
    select_all: "Select all", "Выделить всё";
    open_find: "Find in terminal (Ctrl+Shift+F)", "Поиск в терминале (Ctrl+Shift+F)";
    find_hint: "Find text, match case", "Найти текст с учётом регистра";
    find_next: "Next match (Enter)", "Следующее совпадение (Enter)";
    find_previous: "Previous match (Shift+Enter)", "Предыдущее совпадение (Shift+Enter)";
    find_none: "No matches", "Нет совпадений";
    find_limit: "Up to 1024 characters", "До 1024 символов";
    paste_content: "Clipboard preview", "Предпросмотр вставки";
    details: "Details", "Детали";
    session_error: "Session error", "Ошибка сеанса";
    reopen: "Reconnect", "Открыть снова";
    dismiss_error: "Dismiss error", "Скрыть ошибку";
    invalid_server: "Check the folder name and tags.", "Проверь название папки и теги.";
    save_password: "Save password and connect", "Сохранить пароль и подключиться";
    password_destination: "Save in Windows Credential Manager after a successful login.", "Сохранить в диспетчере учётных данных Windows после успешного входа.";
    use_saved_password: "Use saved password", "Войти с сохранённым паролем";
    forget_password: "Forget password", "Забыть пароль";
    confirm_forget: "Remove the saved password from Windows Credential Manager?", "Удалить сохранённый пароль из диспетчера учётных данных Windows?";
    password_unavailable: "Cannot read the saved password for this login. Enter it manually.", "Сохранённый пароль для этого подключения недоступен. Введи его вручную.";
    password_save_failed: "Could not save this password in Windows Credential Manager.", "Не удалось сохранить пароль в диспетчере учётных данных Windows.";
    password_delete_failed: "Could not remove the password from Windows Credential Manager.", "Не удалось удалить пароль из диспетчера учётных данных Windows.";
    forget_before_edit: "Forget the saved password before changing the login or removing the entry.", "Сначала удали сохранённый пароль. Затем измени подключение или удали сервер.";
    server_missing: "This saved server no longer exists.", "Сервер уже удалён из списка.";
    database_newer: "This profile database needs a newer version of Rusterm.", "Для этой базы подключений нужна более новая версия Rusterm.";
    database_journal: "Could not enable the SQLite write-ahead log.", "Не удалось включить журнал WAL в SQLite.";
    database_invalid: "Unrecognized profile database.", "Неизвестный формат базы подключений.";
    backup_conflict: "The saved backup differs from profiles.json. Keep both files and check their contents.", "Резервная копия отличается от profiles.json. Сохрани оба файла и проверь их содержимое.";
    store_unavailable: "Could not queue the profile for saving. Try again.", "Очередь сохранения недоступна. Повтори попытку.";
    graphite: "Graphite", "Графит";
    north: "North", "Север";
    pine: "Pine", "Хвоя";
    plum: "Plum", "Слива";
    day: "Day", "День";
    window: "Window", "Окно";
    panels: "Panels", "Панели";
    text: "Text", "Текст";
    accent: "Accent", "Акцент";
    terminal_bg: "Terminal background", "Фон терминала";
    terminal_fg: "Terminal text", "Текст терминала";
    terminal_font: "Terminal font", "Шрифт терминала";
    font_size: "Size (px)", "Размер (пкс)";
    line_gap: "Line gap (px)", "Интервал (пкс)";
    cursor_shape: "Cursor", "Курсор";
    cursor_block: "Block", "Блок";
    cursor_beam: "Bar", "Черта";
    cursor_underline: "Underline", "Подчёркивание";
    font_reset: "Reset font and cursor", "Сбросить шрифт и курсор";
    mono_hint: "Choose a monospaced font for aligned columns.", "Для ровных столбцов выбери моноширинный шрифт.";
    appearance: "Appearance", "Оформление";
    invalid_font: "Choose a font, size 10 to 36 and line gap 0 to 12.", "Выбери шрифт, размер от 10 до 36 и интервал от 0 до 12.";
    discard: "Close without saving", "Закрыть без сохранения";
    hex_hint: "HEX, for example #EBBD82", "HEX, например #EBBD82";
    save: "Save", "Сохранить";
    invalid_rgb: "Enter an RGB color", "Нужен цвет RGB";
    text_on_background: "Text and background colors must differ", "Текст совпадает с фоном";
    accent_on_background: "Accent and background colors must differ", "Акцент совпадает с фоном";
    config_missing: "Settings directory unavailable", "Нет каталога настроек";
    palette_too_large: "Palette file is too large", "Файл палитры слишком большой";
    missing_fields: "Enter the host, port and username", "Укажи сервер, порт и пользователя";
    invalid_host: "Check the host and username", "Проверь адрес и имя пользователя";
    host_changed: "The server's host key changed", "Ключ сервера изменился";
    tab_closed: "Tab closed", "Вкладка закрыта";
    key_rejected: "Host key not confirmed", "Ключ не подтверждён";
    session_closed: "Session closed", "Сеанс закрыт";
    connecting: "Connecting", "Подключение";
    verifying_host: "Checking host key", "Проверка ключа";
    authenticating: "Authenticating", "Аутентификация";
    opening_shell: "Opening shell", "Запуск терминала";
    ready: "Connected", "Подключён";
    disconnecting: "Disconnecting", "Завершение сеанса";
    disconnected: "Disconnected", "Отключён";
    exited: "Session ended", "Сеанс завершён";
    connection_lost: "Connection lost", "Связь потеряна";
    error: "Error", "Ошибка";
    lost_detail: "Connection lost. Reconnecting opens a new shell.", "Связь с сервером потеряна. При подключении откроется новый shell.";
    connect_error: "Connection failed. Check the host, port and network.", "Не удалось подключиться. Проверь адрес, порт и соединение.";
    timeout: "The connection timed out. Check that the server is reachable.", "Время ожидания истекло. Проверь доступность сервера.";
    host_key_changed: "The host key changed. Sign-in blocked. Verify the fingerprints with the administrator.", "Ключ сервера изменился. Вход заблокирован. Сверь отпечатки с администратором.";
    auth_error: "The server rejected the login. Check your username and authentication method.", "Сервер отклонил вход. Проверь логин и способ аутентификации.";
    key_error: "Could not open the key. Check its path and passphrase.", "Не удалось открыть ключ. Проверь путь и парольную фразу.";
    shell_error: "The server did not start a shell. Check PTY permissions.", "Сервер не открыл терминал. Проверь разрешения на PTY.";
    local_error: "Local terminal failed. Check that the shell is available.", "Ошибка локального терминала. Проверь доступность оболочки.";
    input_overflow: "The server could not keep up with input. Rusterm stopped the session to avoid running a partial command.", "Сервер не успевает принимать ввод. Сеанс остановлен, чтобы избежать выполнения неполной команды.";
    worker_error: "The session stopped unexpectedly.", "Сеанс неожиданно остановлен.";
    folder_name: "Folder name", "Имя папки";
    transfer_done: "Transfer complete", "Передача завершена";
    sftp_unavailable: "SFTP unavailable. Reconnect to the server.", "SFTP недоступен. Переподключись к серверу.";
    upload_file: "Upload file", "Загрузить файл";
    folder: "Folder", "Папка";
    create_folder: "Create folder", "Создать папку";
    empty_folder: "Empty folder", "Папка пуста";
    terminal: "Terminal", "Терминал";
    together: "Split", "Вместе";
    files: "Files", "Файлы";
    transfer: "Transfer", "Передача";
    reading_folder: "Reading folder", "Чтение папки";
    stop_queue: "Stop queue", "Остановить очередь";
    queue_stopped: "Queue stopped", "Очередь остановлена";
    download_to: "Download to folder", "Скачать в папку";
    to_server: "To server", "На сервер";
    to_computer: "To computer", "На компьютер";
    select_folder: "Choose a folder on your computer", "Выбери папку на компьютере";
    computer: "Computer", "Компьютер";
    pick_local: "Choose a folder on your computer", "Выбрать папку на компьютере";
    loading_folder: "Reading folder…", "Чтение папки…";
    path_controls: "Remove control characters from the path", "В пути есть управляющие символы";
    remote_root: "Enter an absolute server path, for example /var/log", "Укажи путь от корня сервера, например /var/log";
    local_root: "Enter a full path on a local drive", "Укажи полный путь к папке на диске";
    open_local_path: "Open a local folder by path", "Открыть папку на компьютере по пути";
    open_remote_path: "Open a server folder by path", "Открыть папку на сервере по пути";
    path: "Path…", "Путь…";
    back: "Back", "Назад";
    forward: "Forward", "Вперёд";
    up: "Up one level", "На уровень выше";
    copy_path: "Copy path", "Скопировать путь";
    copied: "Path copied", "Путь скопирован";
    refresh: "Refresh", "Обновить";
    remote_path: "Server path", "Путь на сервере";
    local_path: "Local path", "Путь на компьютере";
    open_folder: "Open folder", "Открыть папку";
    ssh_user: "SSH username", "Логин SSH";
    check_password: "Password for this check", "Пароль на время проверки";
    commands_hint: "One SSH command per line", "Команды SSH exec, по одной на строку";
    import_hint: "XLSX, XLS, TXT, CSV or TSV. IP address in column A, name in column B.", "XLSX, XLS, TXT, CSV, TSV. В первом столбце IP, во втором название.";
    checks_failed: "Queue interrupted. Check the results.", "Очередь прервана. Проверь результаты.";
    checks_cancelled: "Stopped. A sent command may have run.", "Остановлено. Отправленная команда могла выполниться.";
    checks_blocked: "Queue stopped. Check the login, host key and command results.", "Очередь остановлена. Проверь вход, ключ и результат команд.";
    untrusted_devices: "Sign in to new hosts over SSH first.", "Для новых адресов сначала войди через SSH.";
    all_checked: "All devices checked.", "Все устройства проверены.";
    read_error: "Could not read the file", "Ошибка чтения файла";
    verify_device: "Sign in to each new IP address over SSH and verify its host key.", "Для нового IP сначала войди по SSH и сверь ключ сервера.";
    missing_credentials: "Enter a username, password and commands.", "Введи логин, пароль и команды.";
    no_eligible_devices: "No devices ready. Sign in to new devices over SSH first.", "Нет адресов для запуска. Для новых устройств сначала войди по SSH.";
    confirm_commands: "Run commands on these devices?", "Выполнить команды на оборудовании?";
    run: "Run", "Выполнить";
    check_schedule: "One device at a time, 2 seconds apart. Retry offline devices after 30 seconds.", "По одному устройству, пауза 2 с. Повтор недоступных через 30 с.";
    verify_profile: "Open profile and verify the host key", "Открыть профиль и сверить ключ";
    reading: "Reading…", "Чтение…";
    import_list: "Import list", "Импорт списка";
    stop: "Stop", "Остановить";
    check: "Check", "Проверить";
    ssh_password: "SSH password", "Пароль SSH";
    ssh_commands: "SSH commands", "Команды SSH";
    too_many_devices: "More than 5000 addresses in the list", "В списке больше 5000 адресов";
    inventory_size: "Choose a file up to 4 MiB", "Выбери файл до 4 МиБ";
    open_xlsx: "Could not open the XLSX file", "Не удалось открыть XLSX";
    workbook_size: "Workbook too large. Save the list as TXT.", "Книга слишком большая. Сохрани список как TXT.";
    no_sheets: "No worksheets", "Нет листов";
    open_xls: "Could not open the XLS file", "Не удалось открыть XLS";
    use_utf8: "Save the list as UTF-8", "Сохрани список в UTF-8";
    inventory_type: "Choose XLSX, XLS, TXT, CSV or TSV", "Выбери XLSX, XLS, TXT, CSV или TSV";
    empty_inventory: "No devices in the file", "В файле нет оборудования";
    pending: "Unchecked", "Не проверен";
    device_connecting: "Connecting…", "Подключение…";
    offline: "Offline", "Недоступен";
    untrusted: "SSH sign-in required", "Нужен вход по SSH";
    key_changed: "Key changed", "Ключ изменился";
    auth_failed: "Sign-in failed", "Ошибка входа";
    checked: "Checked", "Проверен";
    up_to_date: "Rusterm is up to date", "Установлена последняя версия";
    copy_paste: "Ctrl+Shift+C / V   Copy / Paste", "Ctrl+Shift+C / V   Копировать / Вставить";
    new_tab_shortcut: "Ctrl+Shift+T   New connection", "Ctrl+Shift+T   Новое подключение";
    check_updates: "Check for updates", "Проверить обновления";
    checking_updates: "Checking for updates…", "Проверка обновлений…";
    tomorrow: "Tomorrow", "Завтра";
    contact_github: "Connecting to GitHub…", "Подключение к GitHub…";
    verifying_update: "Verifying signature…", "Проверка подписи…";
    close_for_update: "Close sessions to update", "Закрой сеансы для обновления";
    verified: "Update verified", "Обновление проверено";
    install_restart: "Install and restart", "Установить и перезапустить";
    dismiss_message: "Dismiss message", "Закрыть сообщение";
    invalid_file: "Invalid file name", "Недопустимое имя файла";
    invalid_local_name: "Invalid local file name", "Недопустимое имя файла на компьютере";
    invalid_remote_path: "Invalid remote path", "Сервер вернул недопустимый путь";
    file_exists: "File already exists", "Файл уже существует";
    transfer_cancelled: "Transfer cancelled", "Передача отменена";
    save_download: "Cannot save download", "Не удалось сохранить файл";
    regular_file: "Choose a regular file", "Выбери обычный файл";
    source_grew: "Source file grew during transfer", "Исходный файл увеличился во время передачи";
    incomplete_transfer: "Incomplete transfer", "Файл передан не полностью";
    release_metadata: "Invalid release metadata", "Неверные данные о выпуске";
    install_for_updates: "Install Rusterm for Windows x64 to enable updates", "Для обновлений установи Rusterm для Windows x64";
    local_app_data: "Missing LocalAppData", "Каталог LocalAppData недоступен";
    github_error: "Could not connect to GitHub", "Не удалось подключиться к GitHub";
    asset_size: "Release asset too large", "Файл выпуска слишком большой";
    download_interrupted: "Download interrupted", "Загрузка прервана";
    update_cancelled: "Update cancelled", "Обновление отменено";
    incomplete_download: "Incomplete download. Please retry.", "Файл загружен не полностью. Повтори попытку.";
    no_signed_update: "The release does not have a signed Windows update yet", "В выпуске пока нет подписанного обновления для Windows";
    signature_error: "Update signature check failed. Update stopped.", "Подпись не прошла проверку. Обновление остановлено.";
    windows_required: "Windows x64 is required", "Требуется Windows x64";
    verification_interrupted: "Update verification interrupted", "Проверка обновления прервана";
    update_size: "Invalid update file size", "Неверный размер файла обновления";
    use_installed: "Use the installed Rusterm application", "Запусти установленную версию Rusterm";
    verify_helper: "Could not verify the update helper", "Не удалось проверить программу обновления";
    still_running: "Rusterm is still running", "Rusterm ещё работает";
    start_timeout: "Startup timed out", "Время запуска истекло";
    start_failed: "Startup failed", "Не удалось запустить Rusterm";
    update_changed: "Update file changed during installation", "Файл обновления изменился во время установки";
    invalid_arguments: "Invalid update arguments", "Неверные параметры обновления";
    language: "Language", "Язык";
    system: "System", "Системный";
    new_session: "New session", "Новый сеанс";
    switch_language: "Choose language", "Выбрать язык";
    local_shell: "Local shell", "Локальный терминал";
}

messages! {
    read_profiles(error: impl Display): "Could not open the profile database. {error}", "Не удалось открыть базу подключений. {error}";
    server_config_line(line: usize): "Invalid or unsupported OpenSSH directive on line {line}.", "В строке {line} ошибочная или неподдерживаемая директива OpenSSH.";
    server_import_count(count: usize): "Import ({count})", "Импорт ({count})";
    server_skipped(count: usize): "Skipped duplicates ({count})", "Пропущено повторов ({count})";
    server_imported(count: usize): "Added servers ({count})", "Добавлено серверов ({count})";
    server_exported(count: usize): "Exported servers ({count})", "Выгружено серверов ({count})";
    server_file_error(error: impl Display): "Server list error. {error}", "Ошибка списка серверов. {error}";
    save_profile(error: impl Display): "Could not save the profile. {error}", "Не удалось сохранить профиль. {error}";
    save_palette(error: impl Display): "Could not save the palette. {error}", "Не удалось сохранить палитру. {error}";
    paste_to(target: &str): "Paste into {target}?", "Вставить в {target}?";
    save_language(error: impl Display): "Could not save the language. {error}", "Не удалось сохранить язык. {error}";
    hex_digits(index: usize): "Enter six hex digits in field {index}", "Укажи шесть цифр HEX в поле {index}";
    bytes(count: u64): "{count} B", "{count} Б";
    kib(count: f64): "{count:.1} KiB", "{count:.1} КиБ";
    mib(count: f64): "{count:.1} MiB", "{count:.1} МиБ";
    skipped_remote(count: usize): "Skipped {count} links or special files", "Пропущено ссылок и особых файлов, {count}";
    skipped_local(count: usize): "Skipped items, {count}", "Пропущено объектов, {count}";
    queued(name: &str, left: usize): "{name}, {left} queued", "{name}, в очереди {left}";
    download(name: &str): "Download {name}", "Скачать {name}";
    folder_error(error: impl Display): "Could not open the folder. {error}", "Папка недоступна. {error}";
    import_error(error: impl Display): "The list was not replaced. {error}", "Список не заменён. {error}";
    device_progress(done: usize, total: usize): "Checked {done} of {total}", "Проверено {done} из {total}";
    run_summary(count: usize, total: usize, user: &str, commands: usize): "Run {commands} commands on each of {count} selected devices out of {total} as {user}.\nEach line runs separately. Offline devices are retried until stopped. Executed commands cannot be undone.", "Выбрано устройств {count} из {total}. Вход под именем {user}. Команд на устройство {commands}.\nКаждая строка запускается отдельно. Недоступные адреса повторяются по кругу до остановки. Отменить выполненные команды нельзя.";
    unclosed_name(row: usize): "Row {row}, missing closing quote in name", "Строка {row}, не закрыты кавычки имени";
    trailing_text(row: usize): "Row {row}, unexpected text after the closing quote", "Строка {row}, лишний текст после кавычек";
    invalid_ip(row: usize): "Row {row}, invalid IP address", "Строка {row}, неверный IP";
    invalid_device_name(row: usize): "Row {row}, enter a name of 1 to 200 characters", "Строка {row}, укажи имя от 1 до 200 символов";
    duplicate_ip(row: usize, ip: std::net::IpAddr): "Row {row}, IP {ip} is already in the list", "Строка {row}, IP {ip} уже есть в списке";
    command_number(index: usize): "Command {index}…", "Команда {index}…";
    check_command(index: usize): "Check command {index}", "Проверь команду {index}";
    download_version(version: &str): "Download v{version}", "Скачать v{version}";
    update_progress(done: u64, total: String, speed: u64): "{done} / {total} MiB, {speed} KiB/s", "{done} / {total} МиБ, {speed} КиБ/с";
    github_status(status: impl Display): "GitHub returned {status}", "Ответ GitHub, {status}";
    prepare_update(error: impl Display): "Cannot prepare update. {error}", "Не удалось подготовить обновление. {error}";
    start_updater(error: impl Display): "Could not start the updater. {error}", "Не удалось запустить обновление. {error}";
    rollback(version: &str): "Update failed. Still using Rusterm {version}.", "Обновление не удалось. Осталась версия Rusterm {version}.";
    updated(version: &str): "Updated to Rusterm {version}", "Установлена версия Rusterm {version}";
}
