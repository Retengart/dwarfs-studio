### DwarFS

language-name = Русский

## Form fields

field-source = Исходная папка
field-archive = Новый файл образа
field-level = Уровень сжатия (0–9)
field-image = Файл образа
field-destination = Новая папка для файлов
field-pattern = Фильтр имён
field-mountpoint = Папка монтирования (пусто — создать автоматически)
field-local-path = Локальный файл или папка
field-attribute = Имя атрибута

## Commands

action-pack = Создать образ
action-info = Сведения
action-list = Файлы
action-verify = Проверить
action-extract = Извлечь
action-mount = Подключить
action-unmount = Отключить
action-list-attributes = Список
action-read-attribute = Прочитать

## Sidebar

nav-create = Создание
nav-inspect = Проверка
nav-extract = Извлечение
nav-mount = Монтирование
nav-attributes = Атрибуты

## Page titles

title-create = Создать образ
title-inspect = Проверить образ
title-extract = Извлечь файлы
title-mount = Подключить образ
title-attributes = Расширенные атрибуты

## Page instructions

hint-create = Укажите новый файл за пределами исходной папки.
hint-inspect = Перетащите образ сюда, нажмите Ctrl+O или введите путь и нажмите Enter.
hint-extract = Выберите новую папку или файл архива. Выделение в дереве имеет приоритет над маской.
hint-mount = Только чтение через FUSE. Для отключения достаточно точки монтирования.
hint-attributes = Чтение локальных атрибутов и изменение текстовых значений user.*.

## Results and controls

status-ready = Готов к работе
status-cancelling = Отмена…
status-cancelled = Отменено
status-done = Готово
status-failed = Ошибка
theme-light = Светлая тема
theme-dark = Тёмная тема
confirm-write = Записать или заменить атрибут?
confirm-delete = Удалить атрибут?
confirm = Подтвердить
cancel = Отмена
value = Новое значение
compression-hint = 0 быстрее   /   9 компактнее
browse = Обзор
write = Записать
remove = Удалить
file-list = Список файлов
save-report = Сохранить отчёт…
output = Результат
back = Назад
expand = Развернуть
filter = Фильтр вывода
copy = Копировать
clear = Очистить
no-matches = Нет совпадений

## DwarFS operations

outside-source = Сохраните образ за пределами исходной папки.
saved = Образ сохранён в { $path }
empty-image = В образе нет файлов.
verified = Проверка целостности пройдена.
image-read = Образ прочитан.
temporary-folder = Временная папка
extracted = Файлы извлечены в { $path }
protected-image = Для FUSE выберите образ, защищённый от изменений другими пользователями.
busy-mount = В этой точке уже есть смонтированная файловая система.
mount-point = Точка монтирования
empty-mount = Выберите пустую папку для монтирования.
missing-mount = В таблице монтирования не появился DwarFS.
mounted = Образ смонтирован в режиме чтения в { $path }
single-mount = В этой точке нет единственного монтирования DwarFS.
unmounted = Образ отключён от { $path }
user-only = Укажите атрибут user.*.
own-file = Выберите свой файл или папку без символьных ссылок.
updated = Атрибут изменён.
name-required = Укажите имя атрибута.
no-output = Нет вывода.
destination-required = Укажите новый путь назначения.
exists = Путь уже существует: { $path }
missing-parent = Не найдена родительская папка.
staging = Временная папка в { $path }
cancelled = Операция отменена.
publishing = Финальная запись в { $path }
unsafe-directory = Выберите путь в каталоге, защищённом от записи другими пользователями. Проверку не прошёл { $path }.
regular-image = Выберите обычный файл образа: { $path }
exported = Отчёт сохранён в { $path }
picker-error = Не удалось выбрать локальный путь. Проверьте портал выбора файлов XDG.
utf8 = Путь должен быть в UTF-8.
truncated-tail = Показаны последние 24 КиБ вывода.
truncated-head = Показаны только первые 24 КиБ вывода.
reading = Чтение вывода
choose-folder = Выберите папку: { $path }
choose-file = Выберите обычный файл: { $path }
images = Образы DwarFS
all-files = Все файлы
disconnected = Фоновая операция прервалась.
panic = Фоновая операция аварийно завершилась.
spawn = Не удалось запустить фоновый поток
invalid-level = Уровень сжатия должен быть числом от 0 до 9.

## Active operations

running-pack = Создаётся образ
running-verify = Проверяется целостность
running-inspect = Читается образ
running-extract = Извлекаются файлы
running-mount = Подключается образ
running-unmount = Отключается образ
running-write = Изменение атрибута
running-read = Читаются атрибуты
running-picker = Выбор пути
running-export = Экспорт

matching-lines = { $count ->
    [one] { $count } строка
    [few] { $count } строки
    [many] { $count } строк
   *[other] { $count } строки
}

write-report = Не удалось записать отчёт
status-partial = Частичный список

adv-workers = Потоков на пул
adv-memory = Память для блоков (МиБ)
adv-cache = Кеш блоков (МиБ)
adv-readahead = Упреждающее чтение (МиБ)
adv-bits = Размер блока в байтах, 2ⁿ (24 = 16 МиБ)
adv-filters = Правила по порядку, например + *.txt; - *
adv-owner = Владелец (UID)
adv-group = Группа (GID)
adv-time = Время изменения (Unix, с)
adv-keep = Сохранить время доступа и изменения атрибутов
adv-recompress = Пересжать доверенный образ
adv-codec = Алгоритм сжатия блоков
adv-checksum = Контрольная сумма файлов
adv-format = Результат (— = каталог, pax и gnutar = TAR)

browser-search = Поиск по всем путям
browser-selected = Выбрано файлов и ссылок
browser-clear = Снять выделение
browser-invalid = Некорректное или неподдерживаемое дерево файлов
tree-limit = Дерево превышает безопасный предел памяти или вложенности. Сохраните список файлов.
invalid-output = Неожиданный тип результата
raw-metadata = Исходные метаданные (JSON)
privacy = Конфиденциальность
privacy-help = Не сохранять историю и время создания образа. Studio всегда исключает командную строку.
settings-more = Расширенные настройки
queue = Очередь
queue-add = В очередь
queue-run = Запустить очередь
preview-command = Показать команду
tree-load = Дерево файлов
tree-extract = Извлечь выбранное
tree-priority = Выделенные объекты имеют приоритет над маской
profile = Имя профиля
profile-save = Сохранить профиль
remember = Запоминать 10 последних образов на этом компьютере
mounted-list = Подключённые образы
refresh-list = Обновить
space-check = Проверить свободное место
space-free = Доступно
space-original = Данные образа без сжатия
archive-target = Новый файл архива
profile-reset = Сбросить настройки
about-studio = О программе
profile-manager = Профили и последние образы
preview-note = Предварительная команда. Пути в песочнице и временные имена могут отличаться.

tree-name = Имя
tree-size = Размер
tree-mode = Права
workspace = Рабочая область
tools = Инструменты
open-image = Открыть образ
advanced = Параметры
profiles = Профили
command = Команда
report = Экспорт
drop-image = Откройте образ DwarFS или перетащите его сюда
read-only = Только чтение
new-image = Новый образ
level-fast = Быстрее
level-small = Компактнее
hide-sidebar = Боковая панель
close-panel = Закрыть панель
edition-system = Системные утилиты
edition-bundled = Встроенные утилиты
empty-queue = Добавьте операцию из текущей вкладки
no-mounts = Нет подключённых образов
inspect-tab = Файлы
log-tab = Журнал
confirm-path = Объект
results-tab = Результаты
language = Язык
file-preview = Предпросмотр файла
file-properties = Свойства
file-copy-path = Копировать путь
file-unsupported = Предпросмотр недоступен. Поддерживаются текст UTF-8 до 256 КиБ и PNG, JPEG, GIF или WebP до 8 МиБ и 4096 пикселей по каждой стороне.
adv-input-list = Список файлов (полный путь)
adv-header = Файл заголовка (полный путь)
adv-categories = Категоризаторы по порядку
adv-file-hash = Хеш дедупликации (none = выкл.)
adv-order = Порядок размещения данных
adv-resolution = Точность времени
adv-offset = Смещение образа (байт)
adv-disk-writers = Дополнительные потоки записи
adv-archive-filter = Фильтр архива
adv-archive-level = Уровень сжатия архива
adv-remove-header = Удалить заголовок
adv-list-error = Укажите по одному относительному пути внутри исходной папки на строку
adv-path-error = Укажите полный путь к обычному файлу
open-mount = Открыть в файловом менеджере
file-toggle-selection = Изменить выделение
detail-version = Формат
detail-original = Исходная файловая система
detail-compressed = Данные после сжатия
detail-data = Данные до сжатия
detail-block-size = Размер блока
detail-blocks = Количество блоков
detail-inodes = Число индексных узлов
detail-packed-metadata = Метаданные после сжатия
detail-metadata = Метаданные до сжатия
detail-header = Версия заголовка
detail-time = Точность времени (с)
detail-creator = Создано с помощью
detail-date = Дата создания (UTC)
detail-features = Возможности формата
detail-options = Параметры
detail-separator = Разделитель пути
detail-empty = Подходящих свойств нет
detail-overview = Основное
detail-compression = Сжатие
detail-memory = Метаданные
detail-sections = Секции
detail-history = История
detail-algorithms = Алгоритмы (число блоков)
detail-no-history = История не записана
detail-sensitive = Может содержать команды и личные пути
detail-previous = Предыдущая страница
detail-next = Следующая страница
detail-limit = Отчёт превышает 8 МиБ. Сохраните отчёт JSON через «Экспорт».
checksums = Хеш-суммы
pack-elapsed = Прошло
pack-written = Записано
pack-source = Исходный размер
pack-size = Размер образа
pack-memory = Использование памяти
pack-speed = Скорость сжатия
pack-blocks = Записано блоков
pack-files = Файлы
pack-ready = Образ создан
pack-again = К настройкам
pack-finalizing = Завершение записи…
pack-duplicates = Дубликаты файлов
pack-dedup-saved = Экономия на дубликатах
pack-segment-saved = Экономия на сегментах
pack-scanned = Просканировано
config-regular = Требуется обычный файл настроек
queue-changed = Очередь изменена в другом окне. Нажмите «Обновить» в очереди.
adv-list-filter = Список файлов и фильтры нельзя использовать одновременно.
image-draft = Нажмите Enter, чтобы открыть образ
aux-unsafe = Выберите обычный файл заголовка или списка, принадлежащий вам или root. Символьные ссылки и запись для группы или остальных запрещены.
aux-limit = Заголовок и список ограничены 64 МиБ каждый. Список может содержать до 1 000 000 путей.
private-mode = Файловая система не обеспечивает доступ только владельцу. Выберите другое расположение.
verify-pack = Проверить целостность перед сохранением
pack-check-failed = Не удалось проверить образ. Файл не сохранён.
pack-savings = Экономия места
pack-ratio = Коэффициент сжатия
pack-average = Средняя скорость
space-logical = Размер файлов по всем путям
space-unique = Размер файлов без повторного учёта жёстких ссылок
space-surplus = Останется примерно
space-deficit = Не хватает примерно
space-estimate = Оценка не учитывает служебные данные файловой системы, разреженность файлов и формат архива.
queue-active = Очередь используется в другом окне. Обновите её после завершения операции.
queue-unfinished = Статус задания неизвестен. Проверьте другие окна и результат перед повторным запуском.
queue-retry = Вернуть в начало очереди
pack-export = Сохранить JSON с SHA-256
pack-changed = После упаковки образ изменился.
scan-source = Анализ папки
scan-running = Анализ папки…
scan-scope = Вся исходная папка до применения фильтров и списков файлов
scan-folders = Вложенные папки
scan-links = Символические ссылки
scan-hardlinks = Дополнительные жёсткие ссылки
scan-special = Специальные файлы
scan-sparse = Возможно разреженные или сжатые файлы
scan-attributes = Файлы и папки с расширенными атрибутами
scan-acl = Из них с POSIX ACL
scan-errors = Ошибки чтения файлов или метаданных
scan-allocated = Занято на диске без повторного учёта жёстких ссылок
scan-warning = Проверьте восстановление перед удалением оригиналов. Расширенные атрибуты, ACL, специальные файлы и разреженность могут не сохраниться.
compare-images = Сравнить активный образ с этой вкладкой
comparison-scope = Пути, типы, размеры и права. Содержимое файлов не проверялось.
pack-growth = Увеличение размера
comparison-changed = Папка или файл изменились во время сравнения либо размер файла недостоверен.
auto-level = Подобрать
auto-running = Подбор уровня сжатия
auto-hint = Проверяем уровни 1, 4 и 7 на выборке до 8 МиБ из 32 файлов. Применяем самый быстрый из тех, что дают размер в пределах 3% от минимального. Для всей папки результат может отличаться.
auto-sample = Выборка, один поток
auto-empty = Среди первых 4096 записей нет доступных непустых обычных файлов.
auto-unsupported = Выберите папку и автоматический кодек. Уберите фильтры, список файлов, категории и заголовок.
auto-selected = Применён уровень
content-folder = Сравнить с папкой
content-images = Сравнить обычные файлы по пути и SHA-256 с этим образом
content-running = Сравнение содержимого файлов (SHA-256)…
content-invalid = Поток файлов повреждён или неполон. Сравнение прервано.
content-scope = Обычные файлы по относительному пути и SHA-256. Без метаданных, папок и символических ссылок.
tree-disk = Индекс на диске
scan-coverage = Область анализа
scan-caution = Предупреждение
diff-title = Сравнение
diff-result = Результат
diff-equal = Различий нет
diff-empty = Нет записей для сравнения
diff-found = Найдены различия
diff-first = Первый источник
diff-second = Второй источник
diff-left = Только в первом
diff-right = Только во втором
diff-modified = Изменено
diff-same = Совпало
diff-truncated = Показаны первые различия. Итоги учитывают все записи.
auto-title = Пробное сжатие
auto-preset = Уровень
auto-rule = Правило выбора
space-title = Место на диске
diff-status = Статус
diff-path = Относительный путь
history-tool = Утилита
history-argument = Аргумент
history-libraries = Библиотеки
history-system = Система
history-compiler = Компилятор
history-time = Дата и время (UTC)
