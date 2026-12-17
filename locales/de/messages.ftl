### DwarFS

language-name = Deutsch

## Form fields

field-source = Quellordner
field-archive = Neue Abbilddatei
field-level = Komprimierung
field-image = Abbilddatei
field-destination = Neuer Zielordner
field-pattern = Dateimuster
field-mountpoint = Leerer Einhängeordner
field-local-path = Lokale Datei oder Ordner
field-attribute = Attributname

## Commands

action-pack = Abbild erstellen
action-info = Details
action-list = Dateien
action-verify = Prüfen
action-extract = Entpacken
action-mount = Einhängen
action-unmount = Aushängen
action-list-attributes = Auflisten
action-read-attribute = Lesen

## Sidebar

nav-create = Erstellen
nav-inspect = Prüfen
nav-extract = Entpacken
nav-mount = Einhängen
nav-attributes = Attribute

## Page titles

title-create = Abbild erstellen
title-inspect = Abbild prüfen
title-extract = Dateien entpacken
title-mount = Abbild einhängen
title-attributes = Erweiterte Attribute

## Page instructions

hint-create = Neue Datei außerhalb des Quellordners wählen.
hint-inspect = Metadaten und Dateinamen anzeigen oder alle Blöcke prüfen.
hint-extract = Zielordner wird neu angelegt. Muster für alle Dateien leer lassen.
hint-mount = Nur lesbar über FUSE. Zum Aushängen genügt der Einhängepunkt.
hint-attributes = Lokale Attribute lesen oder Textwerte in user.* ändern.

## Results and controls

status-ready = Bereit
status-cancelling = Abbruch…
status-cancelled = Abgebrochen
status-done = Abgeschlossen
status-failed = Fehlgeschlagen
theme-light = Helles Design
theme-dark = Dunkles Design
confirm-write = Attribut schreiben oder ersetzen?
confirm-delete = Attribut entfernen?
confirm = Bestätigen
cancel = Abbrechen
value = Neuer Wert
compression-hint = 0 schnell   /   9 kleinste Datei
browse = Auswählen
write = Schreiben
remove = Entfernen
file-list = Dateiliste
save-report = Bericht speichern…
output = Ausgabe
back = Zurück
expand = Vergrößern
filter = Ausgabe filtern
copy = Kopieren
clear = Leeren
no-matches = Keine Treffer

## DwarFS operations

outside-source = Abbild außerhalb des Quellordners speichern.
saved = Abbild gespeichert unter { $path }
empty-image = Das Abbild ist leer.
verified = Integrität bestätigt.
image-read = Abbild gelesen.
temporary-folder = Temporärer Ordner
extracted = Entpackt nach { $path }
protected-image = Ein Abbild wählen, das andere Benutzer nicht ändern können.
busy-mount = Hier ist bereits ein Dateisystem eingehängt.
mount-point = Einhängepunkt
empty-mount = Leeren Einhängeordner wählen.
missing-mount = DwarFS wurde nicht eingehängt.
mounted = Schreibgeschützt eingehängt unter { $path }
single-mount = Hier muss genau ein DwarFS-Abbild eingehängt sein.
unmounted = Ausgehängt aus { $path }
user-only = Ein user.*-Attribut angeben.
own-file = Eigene Datei oder Ordner ohne Symlinks wählen.
updated = Attribut aktualisiert.
name-required = Attributnamen eingeben.
no-output = Keine Ausgabe.
destination-required = Neues Ziel angeben.
exists = Pfad existiert bereits: { $path }
missing-parent = Übergeordneter Ordner fehlt.
staging = Temporärer Ordner in { $path }
cancelled = Vorgang abgebrochen.
publishing = Speichern unter { $path }
unsafe-directory = Unsichere Verzeichnisrechte für { $path }.
regular-image = Reguläre Abbilddatei wählen: { $path }
exported = Bericht gespeichert unter { $path }
picker-error = Lokaler Pfad nicht verfügbar. Bitte das XDG-Dateiauswahlportal prüfen.
utf8 = Pfad muss UTF-8 sein.
truncated-tail = Die letzten 24 KiB werden angezeigt.
truncated-head = Nur die ersten 24 KiB werden angezeigt.
reading = Ausgabe lesen
choose-folder = Bitte wählen Sie einen Ordner: { $path }
choose-file = Bitte wählen Sie eine reguläre Datei: { $path }
images = DwarFS-Abbilder
all-files = Alle Dateien
disconnected = Verbindung zum Hintergrundprozess verloren.
panic = Hintergrundprozess fehlgeschlagen.
spawn = Start fehlgeschlagen
invalid-level = Stufe von 0 bis 9 wählen.

## Active operations

running-pack = Abbild wird erstellt…
running-verify = Blöcke werden geprüft…
running-inspect = Abbild wird gelesen…
running-extract = Dateien werden entpackt…
running-mount = Abbild wird eingehängt…
running-unmount = Abbild wird ausgehängt…
running-write = Attribut wird geändert…
running-read = Attribute werden gelesen…
running-picker = Pfadauswahl…
running-export = Export läuft…

matching-lines = { $count ->
    [one] { $count } passende Zeile
   *[other] { $count } passende Zeilen
}

write-report = Bericht konnte nicht geschrieben werden
status-partial = Teilansicht
