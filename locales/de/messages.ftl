### DwarFS

language-name = Deutsch

## Form fields

field-source = Quellordner
field-archive = Neue Abbilddatei
field-level = Komprimierung
field-image = Abbilddatei
field-destination = Neuer Zielordner
field-pattern = Dateimuster
field-mountpoint = Einhängeordner (leer für automatische Erstellung)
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
hint-inspect = Abbild hier ablegen, Strg+O drücken oder Pfad eingeben und mit Enter bestätigen.
hint-extract = Neuen Ordner oder Archivdatei wählen. Die Baumauswahl hat Vorrang vor dem Muster.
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

adv-workers = Threads pro Pool
adv-memory = Blockspeicher (MiB)
adv-cache = Blockcache (MiB)
adv-readahead = Vorauslesen (MiB)
adv-bits = Exponent der Blockgröße (24 = 16 MiB)
adv-filters = Regeln der Reihe nach, z. B. + *.txt; - *
adv-owner = Eigentümer (UID)
adv-group = Gruppe (GID)
adv-time = Änderungszeit (Unix-Sekunden)
adv-keep = Zugriffs- und Attributänderungszeiten speichern
adv-recompress = Vertrauenswürdiges Abbild neu komprimieren
adv-codec = Blockkomprimierung
adv-checksum = Dateiprüfsumme
adv-format = Ausgabe (— = Verzeichnis, pax und gnutar = TAR)

browser-search = Alle Pfade durchsuchen
browser-selected = Ausgewählte Dateien und Links
browser-clear = Auswahl aufheben
browser-invalid = Ungültiger oder nicht unterstützter Dateibaum
tree-limit = Speicher- oder Verschachtelungsgrenze erreicht. Dateiliste exportieren.
invalid-output = Unerwarteter Ausgabetyp
raw-metadata = Rohmetadaten (JSON)
privacy = Datenschutz
privacy-help = Verlauf und Erstellungszeit weglassen. Die Befehlszeile wird immer weggelassen.
settings-more = Erweiterte Einstellungen
queue = Warteschlange
queue-add = Einreihen
queue-run = Warteschlange starten
preview-command = Befehl anzeigen
tree-load = Dateibaum
tree-extract = Auswahl entpacken
tree-priority = Auswahl hat Vorrang vor dem Muster
profile = Profilname
profile-save = Profil speichern
remember = Letzte 10 Abbilder auf diesem Rechner merken
mounted-list = Eingehängte Abbilder
refresh-list = Aktualisieren
space-check = Freien Speicher prüfen
space-free = Verfügbar
space-original = Unkomprimierter Inhalt
archive-target = Neue Archivdatei
profile-reset = Optionen zurücksetzen
about-studio = Über Studio
profile-manager = Profile und letzte Abbilder
preview-note = Vorschau. Sandbox- und temporäre Pfade können abweichen.

tree-name = Name
tree-size = Größe
tree-mode = Rechte
workspace = Arbeitsbereich
tools = Werkzeuge
open-image = Abbild öffnen
advanced = Optionen
profiles = Profile
command = Befehl
report = Export
drop-image = DwarFS-Abbild öffnen oder hier ablegen
read-only = Schreibgeschützt
new-image = Neues Abbild
level-fast = Schneller
level-small = Kleiner
hide-sidebar = Seitenleiste
close-panel = Panel schließen
edition-system = Systemprogramme
edition-bundled = Integrierte Programme
empty-queue = Vorgang aus dem aktuellen Tab hinzufügen
no-mounts = Keine eingehängten Abbilder
inspect-tab = Dateien
log-tab = Protokoll
confirm-path = Ziel
results-tab = Ergebnisse
language = Sprache
file-preview = Dateivorschau
file-properties = Eigenschaften
file-copy-path = Pfad kopieren
file-unsupported = Keine Vorschau verfügbar. Unterstützt werden UTF-8-Text bis 256 KiB und PNG, JPEG, GIF oder WebP bis 8 MiB und 4096 Pixel je Seite.
adv-input-list = Dateiliste (absoluter Pfad)
adv-header = Header-Datei (absoluter Pfad)
adv-categories = Kategorisierer in Reihenfolge
adv-file-hash = Deduplizierung (none = aus)
adv-order = Datenreihenfolge
adv-resolution = Zeitauflösung
adv-offset = Image-Offset (Byte)
adv-disk-writers = Zusätzliche Schreibthreads
adv-archive-filter = Archivfilter
adv-archive-level = Archivkompressionsstufe
adv-remove-header = Header entfernen
adv-list-error = Pro Zeile einen relativen Pfad im Quellordner angeben
adv-path-error = Absoluten Pfad zu einer regulären Datei angeben
open-mount = Im Dateimanager öffnen
file-toggle-selection = Auswahl umschalten
detail-version = Format
detail-original = Ursprüngliches Dateisystem
detail-compressed = Komprimierte Daten
detail-data = Unkomprimierte Daten
detail-block-size = Blockgröße
detail-blocks = Blöcke
detail-inodes = Inodes
detail-packed-metadata = Komprimierte Metadaten
detail-metadata = Unkomprimierte Metadaten
detail-header = Header-Version
detail-time = Zeitauflösung (s)
detail-creator = Erstellt mit
detail-date = Erstellt am (UTC)
detail-features = Funktionen
detail-options = Optionen
detail-separator = Pfadtrennzeichen
detail-empty = Keine passenden Eigenschaften
detail-overview = Übersicht
detail-compression = Kompression
detail-memory = Metadaten
detail-sections = Sektionen
detail-history = Verlauf
detail-algorithms = Kompression (Blöcke)
detail-no-history = Kein Verlauf gespeichert
detail-sensitive = Kann Befehle und private Pfade enthalten
detail-previous = Vorherige Seite
detail-next = Nächste Seite
detail-limit = Dieser Bericht ist größer als 8 MiB. Speichern Sie den JSON-Bericht über Export.
checksums = Prüfsummen
pack-elapsed = Laufzeit
pack-written = Geschrieben
pack-source = Ausgangsgröße
pack-size = Abbildgröße
pack-memory = Speicherbedarf
pack-speed = Kompressionsgeschwindigkeit
pack-blocks = Geschriebene Blöcke
pack-files = Dateien
pack-ready = Abbild erstellt
pack-again = Zurück zu den Einstellungen
pack-finalizing = Schreibvorgang wird abgeschlossen…
pack-duplicates = Dateiduplikate
pack-dedup-saved = Durch Deduplizierung gespart
pack-segment-saved = Durch Segmentierung gespart
pack-scanned = Gescannt
config-regular = Eine reguläre Konfigurationsdatei ist erforderlich
queue-changed = Die Warteschlange wurde in einem anderen Fenster geändert. Klicken Sie dort im Bereich Warteschlange auf „Aktualisieren“.
adv-list-filter = Dateiliste und Filter können nicht gleichzeitig verwendet werden.
image-draft = Pfad mit Enter öffnen
aux-unsafe = Nur reguläre Header- und Listendateien im Besitz von Ihnen oder root ohne symbolische Links oder Schreibrechte für Gruppe oder andere verwenden.
aux-limit = Header und Eingabeliste sind jeweils auf 64 MiB begrenzt. Die Liste darf bis zu 1.000.000 Pfade enthalten.
private-mode = Dieses Dateisystem kann den Zugriff nicht auf den Eigentümer beschränken. Wählen Sie ein anderes Ziel.
verify-pack = Integrität vor dem Speichern prüfen
pack-check-failed = Prüfung fehlgeschlagen. Abbild wurde nicht gespeichert.
pack-savings = Platzersparnis
pack-ratio = Kompressionsverhältnis
pack-average = Mittlere Geschwindigkeit
space-logical = Dateigröße je Pfad summiert
space-unique = Dateigröße bei einmaliger Zählung harter Links
space-surplus = Geschätzter verbleibender Platz
space-deficit = Geschätzter Fehlbetrag
space-estimate = Die Schätzung berücksichtigt weder Dateisystem-Overhead noch Sparse-Dateien oder Archivkodierung.
queue-active = Die Warteschlange ist in einem anderen Fenster aktiv. Aktualisieren Sie sie nach Abschluss.
queue-unfinished = Auftragsstatus unbekannt. Prüfen Sie vor dem erneuten Start andere Fenster und die Ausgabe.
queue-retry = An den Anfang zurückstellen
pack-export = JSON mit SHA-256 speichern
pack-changed = Das Abbild wurde nach dem Erstellen geändert.
scan-source = Ordner analysieren
scan-running = Ordner wird analysiert…
scan-scope = Gesamter Quellordner vor Anwendung von Filtern und Dateilisten
scan-folders = Unterordner
scan-links = Symbolische Links
scan-hardlinks = Zusätzliche harte Links
scan-special = Spezialdateien
scan-sparse = Möglicherweise dünn belegte oder komprimierte Dateien
scan-attributes = Dateien und Ordner mit erweiterten Attributen
scan-acl = Davon mit POSIX-ACLs
scan-errors = Lese- oder Metadatenfehler
scan-allocated = Belegter Speicher bei einmaliger Zählung harter Links
scan-warning = Prüfen Sie die Wiederherstellung vor dem Löschen der Originale. Erweiterte Attribute, ACLs, Spezialdateien und dünne Belegung können verloren gehen.
compare-images = Aktives Abbild mit diesem Tab vergleichen
comparison-scope = Pfade, Typen, Größen und Rechte. Dateiinhalte wurden nicht geprüft.
pack-growth = Größenzunahme
comparison-changed = Der Ordner oder die Datei wurde während des Vergleichs geändert oder die Dateigröße ist unzuverlässig.
auto-level = Automatisch
auto-running = Kompressionsstufen werden getestet
auto-hint = Testet 1, 4 und 7 mit bis zu 8 MiB aus 32 Dateien. Wählt die schnellste Stufe bis 3% über der kleinsten Abbildgröße. Das Gesamtergebnis kann abweichen.
auto-sample = Stichprobe, ein Worker
auto-empty = Keine lesbaren, nicht leeren regulären Dateien in den ersten 4096 Einträgen.
auto-unsupported = Ordner mit automatischer Kompression ohne Filter, Dateiliste, Kategorien oder Header wählen.
auto-selected = Angewendete Stufe
content-folder = Mit Ordner vergleichen
content-images = Reguläre Dateien nach Pfad und SHA-256 mit diesem Abbild vergleichen
content-running = Dateiinhalte werden verglichen (SHA-256)…
content-invalid = Ungültiger oder unvollständiger Datenstrom. Vergleich abgebrochen.
content-scope = Reguläre Dateien nach relativem Pfad und SHA-256. Ohne Metadaten, Ordner und symbolische Links.
tree-disk = Index auf Datenträger
scan-coverage = Umfang
scan-caution = Warnung
diff-title = Vergleich
diff-result = Ergebnis
diff-equal = Keine Unterschiede gefunden
diff-empty = Keine Einträge zum Vergleichen
diff-found = Unterschiede gefunden
diff-first = Erste Quelle
diff-second = Zweite Quelle
diff-left = Nur in der ersten Quelle
diff-right = Nur in der zweiten Quelle
diff-modified = Geändert
diff-same = Übereinstimmend
diff-truncated = Nur die ersten Unterschiede werden angezeigt. Die Summen enthalten alle Einträge.
auto-title = Kompressionstest
auto-preset = Stufe
auto-rule = Auswahlregel
space-title = Speicherplatz
diff-status = Status
diff-path = Relativer Pfad
history-tool = Werkzeug
history-argument = Argument
history-libraries = Bibliotheken
history-system = System
history-compiler = Compiler
history-time = Zeitpunkt (UTC)
