# happy zapret

**happy zapret** — приложение для Windows, которое управляет [zapret-discord-youtube](https://github.com/Flowseal/zapret-discord-youtube) от Flowseal: проверяет доступность YouTube и Discord, подбирает лучший профиль ALT, устанавливает обновления и следит за [TGWSProxy](https://github.com/Flowseal/tg-ws-proxy).

## Скриншоты

### Главное окно

![Главное окно happy zapret](docs/preview.png)

*Активный профиль, результаты проверки и состояние TGWSProxy.*

### Уведомление

![Уведомление happy zapret](docs/notification.png)

*Уведомление в трее с прогрессом проверки.*

## Возможности

- Проверка доступа к YouTube (сайт и миниатюры), Discord API и Cloudflare по HTTPS.
- Автоматический подбор лучшего профиля среди `general (ALT*)`.
- Сравнительная таблица профилей с медианами, разбросом и джиттером.
- Обновление zapret из релизов Flowseal с проверкой SHA-256.
- Контроль версии и состояния TGWSProxy.
- Работа из трея, автозапуск, задания в Планировщике Windows.

## Установка

1. Скачайте **`happy-zapret-setup.exe`** со страницы [релизов](https://github.com/tinipo/happy-zapret/releases/latest).
2. Закройте уже запущенный zapret (`winws.exe` / `winws2.exe`), если он работает.
3. Запустите установщик и подтвердите запросы. Понадобятся права администратора и доступ к GitHub.

Что делает установщик:

- скачивает zapret 2.0.0 от Flowseal и сверяет SHA-256 архива;
- по желанию скачивает TGWSProxy 1.12.0 и сверяет его SHA-256;
- копирует программу в `C:\Program Files\happy zapret`, создаёт ярлык на рабочем столе и две задачи в Планировщике Windows;
- предлагает добавить автозапуск при входе в Windows.

Требования: Windows x64, .NET Framework 4.x (входит в Windows 10/11), доступ к GitHub.

## Как пользоваться

При входе в Windows приложение работает в трее и показывает небольшое уведомление справа с ходом проверки. Главное окно открывается вручную:

- ярлыком на рабочем столе;
- двойным щелчком по значку из трёх звёзд в области уведомлений;
- щелчком по уведомлению.

Крестик скрывает окно. Для полного выхода нажмите правой кнопкой по значку в трее → **«Выход»**. Сам zapret при этом продолжит работать.

После первичной настройки запуск и подбор ALT выполняются заданиями `happy zapret` в Планировщике Windows; запрос UAC остаётся только для установки обновлений и очистки защищённых сборок. Ручной запуск BAT-файлов эти задания не использует.

### Кнопки

| Кнопка | Действие |
|---|---|
| **Проверить сейчас** | Проверяет доступность YouTube с миниатюрами, Discord API и время ответа Cloudflare по HTTPS. Это не тест скорости: скорость видео и голосовой UDP-трафик не измеряются. При повторном сбое сначала проверяется доступность интернета, затем запускается перебор профилей. |
| **Подобрать ALT** | По очереди запускает `general (ALT)`, `general (ALT2)` и остальные номерные профили. Возможны краткие обрывы связи. Среди прошедших проверку выбирается профиль с наименьшим баллом (с учётом Cloudflare), затем победитель перепроверяется. При отмене или неудаче возвращается исходный профиль. Не запускайте другие BAT во время подбора. |
| **Глаз** | Проверяет те же профили и возвращает исходный ALT. Открывает таблицу, отсортированную по возрастанию балла: медианы в мс и джиттер Cloudflare, при наведении — все три замера. Первая строка — рекомендация, точка — текущий профиль, «!» — ошибка, прочерк в балле — профиль исключён из автовыбора. |
| **Обновления** | Проверяет новые версии zapret и TGWSProxy. Для zapret скачивает ZIP, сверяет SHA-256 и собирает отдельную сборку. |
| **Убрать старые сборки** | Отправляет в корзину только неактивные сборки, созданные самим приложением, в которых нет файлов `hosts*`. Исходные папки и архивы в «Загрузках» не трогает. |
| **Папка zapret** | Открывает папку активной сборки zapret. |
| **Журнал** | Открывает `watch.log`. |
| **Автозапуск** | Включает или отключает запуск при входе в Windows. |

В таблице сравнения кнопка **«Выбрать»** включает профиль, делает пять замеров и сохраняет выбор, даже если часть сайтов не ответила. Если запуск не удался, приложение пытается вернуть предыдущий профиль. Закрытие таблицы без выбора оставляет исходный ALT.

## Как считается результат

- Проверка — пять серий параллельных запросов. При переборе профилей — три серии на каждый ALT, победитель проходит ещё пять проверок.
- **YouTube** оценивается по более медленному из двух ответов: сайт (`generate_204`) и начало загрузки миниатюры. **Discord** — по ответу API шлюза. Время включает установку HTTPS-соединения.
- Крупные цифры — медиана успешных запросов. **Δ** — разброс (максимум минус минимум). Высота столбиков — время до 1200 мс для YouTube/Discord и до 300 мс для Cloudflare; точное значение видно при наведении. **5/5** — все запросы прошли.
- **Cloudflare** проверяется через `https://speed.cloudflare.com/__down?bytes=0`. Перед серией для каждого ALT открывается отдельное соединение, первый запрос исключается из замеров. **J** — джиттер: средняя абсолютная разница задержек соседних успешных запросов (пропуски не склеиваются).
- **Балл ALT** = медиана YouTube + медиана Discord + 2 × медиана Cloudflare + 3 × джиттер + 6000 × доля ошибок Cloudflare. Если Cloudflare не ответил ни разу, его вклад равен 12 000. Чем меньше балл, тем лучше. Если Cloudflare недоступен на всех профилях, выбор идёт по YouTube и Discord. Ошибка только Cloudflare не запускает автоподбор.
- **Оценка**: «Есть сбои» — хотя бы одна ошибка; «Медленно» — худшая медиана выше 1200 мс; «Большой разброс» — разброс больше 500 мс; «Быстро» — медианы до 400 мс включительно; иначе «Нормально». Оценка относится только к текущей серии.
- Когда YouTube и Discord доступны, приложение отдельно отмечает сбои Cloudflare, джиттер выше 40 мс или медиану выше 200 мс — это ориентиры приложения, а не оценка игрового пинга.

## Обновления

При обновлении zapret приложение:

- запрашивает последний релиз [Flowseal/zapret-discord-youtube](https://github.com/Flowseal/zapret-discord-youtube);
- скачивает ZIP и сверяет SHA-256 с контрольной суммой из релиза GitHub;
- создаёт отдельную сборку, перенося пользовательские `hosts*`, списки `*-user.txt`, `ipset-all.txt*` и флаги `*.enabled`; настройка Hypixel переносится в совместимый ALT11;
- системный `hosts` не изменяет; ручные правки BAT не объединяет;
- при неудаче возвращает предыдущую сборку.

Кнопка «Обновления» также проверяет релизы [Flowseal/tg-ws-proxy](https://github.com/Flowseal/tg-ws-proxy) и показывает, доступна ли новая версия TGWSProxy. Ссылки «Релизы» / «Обновить» открывают страницу загрузки — TGWSProxy устанавливается вручную.

## TGWSProxy

- Запускается при проверке после входа в Windows, по кнопке **«Проверить сейчас»** и при подборе ALT, если ещё не запущен.
- В установленной версии используется `%LOCALAPPDATA%\Zapret Watch\TgWsProxy_windows.exe`, порт берётся из `%APPDATA%\TgWsProxy\config.json`.
- Настройки Telegram и прокси приложение не изменяет. Выход из happy zapret не закрывает TGWSProxy.
- Проверяются владелец порта, подключение к локальному IPv4 и число установленных внешних TCP-соединений IPv4. Эти данные не подтверждают доставку сообщений через Telegram.

## Где что лежит

| Что | Путь |
|---|---|
| Программа и zapret | `C:\Program Files\happy zapret` |
| Журнал заданий | `C:\Program Files\happy zapret\service.log` |
| Журнал приложения и состояние | `%LOCALAPPDATA%\Zapret Watch` (`watch.log`, `active.txt`) |
| TGWSProxy | `%LOCALAPPDATA%\Zapret Watch\TgWsProxy_windows.exe` |
| Настройки TGWSProxy | `%APPDATA%\TgWsProxy\config.json` |
| Задачи Планировщика | `happy zapret - check` и `happy zapret - scan` (в имени также указан SID пользователя) |

## Удаление

1. Снимите галочку «Автозапуск» в приложении.
2. Закройте happy zapret (правая кнопка по значку в трее → «Выход») и zapret.
3. Удалите в Планировщике Windows оба задания `happy zapret` своей учётной записи.
4. Удалите папку `C:\Program Files\happy zapret`, папку `%LOCALAPPDATA%\Zapret Watch` и ярлык с рабочего стола.

## Сборка из исходников

Нужен Windows x64 с .NET Framework 4.x (в Windows 10/11 уже есть `csc.exe` и WPF). Команды выполняются в PowerShell из корня репозитория.

**Приложение** (`happy zapret.exe`):

```powershell
& "$env:windir\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /codepage:65001 /optimize+ /r:System.Web.Extensions.dll /r:System.IO.Compression.FileSystem.dll /r:System.IO.Compression.dll /r:Microsoft.VisualBasic.dll /target:winexe /r:System.Xaml.dll /lib:"$env:windir\Microsoft.NET\Framework64\v4.0.30319\WPF" /r:WindowsBase.dll /r:PresentationCore.dll /r:PresentationFramework.dll /win32icon:stars.ico /resource:manifest.txt,manifest /resource:animation.gif,animation "/out:happy zapret.exe" *.cs
```

**Установщик** (`happy-zapret-setup.exe`):

```powershell
& "$env:windir\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /codepage:65001 /optimize+ /define:SHARE /platform:x64 /r:System.Web.Extensions.dll /r:System.IO.Compression.FileSystem.dll /r:System.IO.Compression.dll /r:Microsoft.VisualBasic.dll /target:winexe /r:System.Xaml.dll /lib:"$env:windir\Microsoft.NET\Framework64\v4.0.30319\WPF" /r:WindowsBase.dll /r:PresentationCore.dll /r:PresentationFramework.dll /win32icon:stars.ico /resource:animation.gif,animation "/out:happy-zapret-setup.exe" *.cs
```

- Обычная сборка использует локальную папку `Downloads\zapret-discord-youtube-1.10.3` и сверяет 63 её файла с `manifest.txt`. Она настроена на компьютер автора и не предназначена для установки на другие ПК.
- Сборка с `/define:SHARE` — установщик для Windows x64: скачивает zapret 2.0.0 и (по выбору) TGWSProxy 1.12.0 с GitHub, проверяя SHA-256.

## Структура репозитория

| Файл | Назначение |
|---|---|
| `Window.cs` | главное окно, уведомление и значок в трее |
| `Engine.cs` | запуск/остановка zapret, проверки, подсчёт баллов, подбор ALT |
| `Compare.cs` | сравнительная таблица профилей и выбор ALT |
| `Updates.cs` | обновление zapret из релизов Flowseal |
| `Telegram.cs` | проверка и запуск TGWSProxy |
| `Setup.cs` | установка, задачи Планировщика, защищённый режим |
| `FirstRun.cs` | первый запуск установщика (вариант `SHARE`) |
| `Sprite.cs` | отрисовка ASCII-спрайта из `animation.gif` |
| `manifest.txt` | SHA-256 файлов локальной сборки zapret |
| `stars.ico`, `animation.gif` | иконка и анимация |
| `docs/` | скриншоты для README |

## Благодарности

- [Flowseal/zapret-discord-youtube](https://github.com/Flowseal/zapret-discord-youtube) — zapret-сборка, обновления и BAT-профили.
- [Flowseal/tg-ws-proxy](https://github.com/Flowseal/tg-ws-proxy) — TGWSProxy.
- ASCII-анимация: [giphy.com](https://giphy.com/gifs/art-ascii-detudoumpouku-HwE6lukm7fgqY). В приложении белый фон становится прозрачным, символы — белыми.
