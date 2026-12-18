//! Translate only application messages. Transcripts, names and user rules are never localized.
pub fn message(uk: &str, english: bool) -> &str {
    if !english {
        return uk;
    }
    match uk {
        "Відбір не завершено" => "Review incomplete",
        "Не вдалося записати правила" => "Could not save rules",
        "Потрібен Antigravity CLI. Відкрийте Підключення." => "Antigravity CLI is required. Open Connections.",
        "Не вдалося запустити agy" => "Could not start agy",
        "Ця версія agy не підтримує аудіо. Оновіть CLI." => "This version of agy does not support audio. Update the CLI.",
        "Тред недоступний. Почніть новий контекст або перевірте вхід." => "Thread unavailable. Start a new context or check your sign-in.",
        "Helium Low недоступна у вашому акаунті" => "Helium Low is unavailable on this account",
        "Канал agy закрито" => "The agy channel closed",
        "Немає відповіді Antigravity" => "No response from Antigravity",
        "Заблоковано запит дозволів ACP" => "Blocked ACP permission request",
        "Інструменти вимкнені" => "Tools are disabled",
        "Некоректна відповідь ACP" => "Invalid ACP response",
        "Відповідь завелика" => "Response too large",
        "Помилка Antigravity. Перевірте вхід, модель та ліміт." => "Antigravity error. Check your sign-in, model and quota.",
        "Запис оброблено не повністю" => "Only part of the audio was processed",
        "Очікувався JSON з транскрипцією" => "Expected a JSON transcript",
        "Зайві дані у відповіді" => "Unexpected data in the response",
        "Не вдалося розчути фразу" => "Speech was unclear",
        "Неприпустимі символи у відповіді" => "Invalid characters in response",
        "Потрібні whisper-cli і локальна модель. Хмарне диктування призупинено до вимкнення приватного режиму." => "Install whisper-cli and a local model. Cloud dictation was skipped.",
        "Помилка збереження" => "Could not save",
        "Вставлено" => "Inserted",
        "Не вдалося видалити скасований запис." => "Could not delete the cancelled recording.",
        "Скасовано" => "Cancelled",
        "Відновлено в треді" => "Recovered in Thread",
        "Фокус змінився. Текст не вставлено." => "Focus changed. Text was not inserted.",
        "Фокус змінився. Скопіюйте текст із треду." => "Focus changed. Copy the text from Thread.",
        "Приватну фразу оброблено локально без запису в історію." => "Private phrase processed locally without history.",
        "Приватну фразу скасовано або не вдалося вставити. Текст не збережено." => "Private phrase cancelled or insertion failed. No text was saved.",
        "Каталог оновлено" => "Catalog updated",
        "Приватна фраза · лише локально" => "Private phrase · on device only",
        "Не вдалося підготувати нову сесію. Попередня залишається активною." => "Could not start a new session. The previous one remains active.",
        "Нова правка у словнику" => "New dictionary correction",
        "Виберіть підключення і натисніть «Зберегти»" => "Select a connection and click Save",
        "Виберіть поле в іншій програмі для приватної фрази" => "Choose a field in another app for a private phrase",
        "Приватно · Whisper" => "Private · Whisper",
        "Запис" => "Recording",
        "Обробка" => "Processing",
        "Коротке натискання" => "Short key press",
        "Не вдалося зберегти WAV на цьому Mac." => "Could not save the WAV on this Mac.",
        "Перезапустіть Golos" => "Restart Golos",
        "Вільні руки" => "Hands-free",
        "Наступна фраза через Whisper. Без історії, контексту та навчання." => "The next phrase uses Whisper without history, context or learning.",
        "Приватне диктування вимкнено." => "Private dictation off.",
        "Дочекайтеся завершення диктування" => "Wait for dictation to finish",
        "Некоректні налаштування" => "Invalid settings",
        "Збережено" => "Saved",
        "Оновлюю каталог…" => "Refreshing catalog…",
        "Порожній ключ" => "Empty key",
        "Keychain оновлено" => "Keychain updated",
        "Репліку не знайдено" => "Entry not found",
        "Не вдалося скопіювати" => "Copy failed",
        "Скопійовано" => "Copied",
        "Порожня правка" => "Empty edit",
        "Запис відсутній" => "Recording missing",
        "Не вдалося видалити WAV" => "Could not delete WAV",
        "Аудіо видалено. Текст залишився у треді." => "Audio deleted. Text is still in Thread.",
        "Поверніть початковий сервіс для повтору" => "Switch back to the original provider to retry",
        "Запис недоступний" => "Recording unavailable",
        "Правку не знайдено" => "Correction not found",
        "Словник заповнений" => "Dictionary full",
        "Дія недоступна" => "Action unavailable",
        "Помилка аудіопотоку" => "Audio stream error",
        "Мікрофон недоступний" => "Microphone unavailable",
        "Немає доступу до мікрофона" => "No microphone access",
        "Перевірте доступ до мікрофона" => "Check microphone permission",
        "Не вдалося почати запис" => "Could not start recording",
        "Зв’язок із мікрофоном втрачено" => "Microphone disconnected",
        "Помилка запису" => "Recording error",
        "Потрібен дозвіл Доступність" => "Accessibility permission required",
        "Захищене поле" => "Secure field",
        "Приватну фразу не вставлено" => "Private phrase was not inserted",
        "Не вдалося вставити" => "Insertion failed",
        "Буфер обміну недоступний" => "Clipboard unavailable",
        "Буфер завеликий для відновлення" => "Clipboard too large to restore",
        "Не вдалося зберегти буфер" => "Could not save clipboard",
        "Буфер змінено" => "Clipboard changed",
        "Виберіть модель" => "Choose a model",
        "Golos уже працює. Завершіть іншу версію з меню." => "Golos is already running. Quit the other version from its menu.",
        "Цей спосіб не використовує API-ключ" => "This connection does not use an API key",
        "Не вдалося оновити Keychain" => "Could not update Keychain",
        "HTTPS недоступний" => "HTTPS unavailable",
        "Немає відповіді сервісу. Автоповтор вимкнено." => "No response from provider. Automatic retry is disabled.",
        "Помилка формату відповіді" => "Invalid response format",
        "Каталог недоступний" => "Catalog unavailable",
        "Встановіть whisper.cpp" => "Install whisper.cpp",
        "Виберіть локальну модель Whisper" => "Choose a local Whisper model",
        "Немає тимчасового каталогу" => "No temporary folder",
        "Немає місця для запису" => "No space for recording",
        "Запис неможливий" => "Cannot record",
        "whisper-cli недоступний" => "whisper-cli unavailable",
        "Whisper не зміг обробити запис" => "Whisper could not process the recording",
        "Помилка Whisper" => "Whisper error",
        "Потрібен WAV до 5 хвилин" => "Choose a WAV up to 5 minutes long",
        "Додайте ключ у Підключення" => "Add a key in Connections",
        "Перевірте ключ" => "Check the key",
        "Немає результату OpenRouter" => "No result from OpenRouter",
        "Невідоме підключення" => "Unknown connection",
        "Немає результату Gemini" => "No result from Gemini",
        "Невірна відповідь Helium" => "Invalid Helium response",
        "Невідомий номер правки" => "Unknown correction number",
        "Helium недоступний" => "Helium unavailable",
        "Не вдалося створити локальний каталог" => "Could not create local folder",
        "Неочікуване посилання на каталог" => "Unexpected folder link",
        "Немає доступу до каталогу" => "Folder access denied",
        "Не вдалося зберегти дані" => "Could not save data",
        "Не вдалося оновити файл" => "Could not update file",
        "Перевірте налаштування або розмір словника" => "Check settings or dictionary size",
        "Не вдалося відкрити стан" => "Could not open saved state",
        "Пошкоджено файл стану. Оригінал збережено." => "Saved state damaged. The original was preserved.",
        "Редагувати" => "Edit",
        "Скасувати" => "Undo",
        "Вирізати" => "Cut",
        "Копіювати" => "Copy",
        "Вставити" => "Paste",
        "Виділити все" => "Select All",
        "Закрити" => "Close",
        "Відкрити тред" => "Open Thread",
        "Підключення" => "Connections",
        "Словник" => "Dictionary",
        "Навички" => "Skills",
        "Налаштування" => "Settings",
        "Як почати" => "Get started",
        "Додати виділене слово" => "Add selected word",
        "Перевірити оновлення" => "Check for updates",
        "Зберегти діагностику" => "Save diagnostics",
        "Завершити Golos" => "Quit Golos",
        "Приватна фраза · увімкнути або скасувати" => "Toggle private phrase",
        "Golos · налаштування диктування" => "Golos · Dictation settings",
        "Версія Golos невідома" => "Unknown Golos version",
        "Невідома версія релізу" => "Unknown release version",
        "Очікується стабільний реліз" => "Waiting for a stable release",
        "Завантажте оновлення зі сторінки релізу й замініть застосунок після завершення Golos." => "Download the update from the release page. Quit Golos before replacing the app.",
        "Новішої стабільної версії немає." => "No newer stable version is available.",
        "Не вдалося перевірити реліз. Спробуйте пізніше." => "Could not check for updates. Try again later.",
 "Перевірте тривалість тиші"=>"Check the silence duration",
 "Кожна команда має містити від 2 до 7 слів і не повторюватися"=>"Use unique phrases with 2–7 words",
 "Додайте команду або виберіть час тиші"=>"Add a command or choose a silence timer",
 "Команди недоступні. Завершіть запис клавішею."=>"Commands unavailable. Use the shortcut to finish recording.",
 "Чернетка залишилась у полі. Надішліть її вручну."=>"Draft left in the text field. Send it manually.",
 "Вправа завершена. Надсилання імітовано."=>"Practice complete. Sending was simulated.",
 "Підтвердьте надсилання в меню Golos"=>"Confirm sending in the Golos menu",
 "Натиснуто кнопку надсилання. Перевірте чат."=>"Send button pressed. Check the conversation.",
 "Надсилання не підтверджено. Перевірте чат."=>"Send unconfirmed. Check the conversation.",
 "Потрібні whisper-cli та ggml-base.bin"=>"Install whisper-cli and ggml-base.bin",
 _ => uk,
    }
}

pub fn notice(text: &str, english: bool) -> String {
    if english {
        if text.starts_with("HTTP ") {
            return text.replace(
                "перевірте ключ, ліміт і модель",
                "check your key, quota and model",
            );
        }
        if text.starts_with("Тест · ") {
            return text
                .replacen("Тест · ", "Test · ", 1)
                .replacen(" мс · ", " ms · ", 1);
        }
        if text.starts_with("Встановлено ") {
            if let Some((versions, note)) = text.split_once(". Публічний реліз ") {
                if let Some((version, detail)) = note.split_once(". ") {
                    return format!(
                        "Installed {}. Public release {version}. {}",
                        versions.trim_start_matches("Встановлено "),
                        message(detail, true)
                    );
                }
            }
        }
    }
    message(text, english).to_owned()
}

#[test]
fn localizes_app_messages_only() {
    assert_eq!(notice("Збережено", true), "Saved");
    assert_eq!(notice("Тест · 30 мс · мс", true), "Test · 30 ms · мс");
    assert_eq!(notice("Вставлено", false), "Вставлено");
    assert_eq!(notice("abc", true), "abc");
}
