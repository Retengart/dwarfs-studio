### DwarFS

language-name = Русский

## Form fields

field-source = Исходная папка
field-archive = Новый файл образа
field-level = Уровень сжатия (0–9)
field-image = Файл образа
field-destination = Новая папка для файлов
field-pattern = Фильтр имён
field-mountpoint = Пустая папка для монтирования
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
hint-inspect = Посмотрите метаданные, список файлов или проверьте каждый блок.
hint-extract = Папка будет создана. Оставьте фильтр пустым для извлечения всех файлов.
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
