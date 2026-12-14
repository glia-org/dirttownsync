Dirt Town Sync: Datenschutz
===========================

Dirt Town Sync läuft auf deinem PC. Es liest das Protokoll und die Speicherstände des Spiels und sendet die Welten deiner
Crew nur an den eigenen Speicher der Crew, zum Beispiel im Cloudflare-Konto der Person, die die Crew gegründet hat. Es
führt ein eigenes Protokoll auf deinem PC.

An die Person, die Dirt Town Sync macht, geht nichts, außer du sendest eine Meldung oder erlaubst Absturzberichte.

Eine Meldung, die du sendest
----------------------------

Wenn du in „Problem oder Idee melden“ (in den Einstellungen oder im Menü des Infobereichs) auf „Senden“ drückst, sendet
Dirt Town Sync:

- ob es ein Problem oder eine Idee ist, deinen Text und den Kontakt, falls du einen angegeben hast;
- die Version von Dirt Town Sync und deine Windows-Version;
- wenn „Diagnose mitsenden“ angehakt ist: die Diagnose, die dir der Dialog vor dem Senden zeigt. Sie sagt, ob das Spiel
  gefunden wurde, welche Version, Steam-Build und Sprache es hat, in wie vielen Crews du bist und welchen Speicher sie
  nutzen, wie viele Welten du hast und wie viele davon geteilt sind, deine Einstellungen und die letzten 200 Zeilen des
  Protokolls von Dirt Town Sync.

Ein Absturzbericht, wenn du ihn erlaubst
----------------------------------------

Wenn Dirt Town Sync abstürzt oder auf einen Fehler stößt, schreibt es einen Absturzeintrag auf deinen PC. Beim nächsten
Start zeigt es dir den Eintrag und fragt, ob er gesendet werden soll („Absturzberichte“ in den Einstellungen: „Nach einem
Absturz fragen“, die Voreinstellung; „Immer senden“; „Nie“). Ein Absturzbericht enthält die Fehlermeldung, die Stelle im
Code von Dirt Town Sync, an der sie auftrat, die Versionen von Dirt Town Sync und Windows und die letzten 50 Zeilen des
eigenen Protokolls.

Was nie gesendet wird
---------------------

In allem, was gesendet wird, ist dein Windows-Benutzerordner als %USERPROFILE% geschrieben; Steam-Kontonummern, die IDs
deines PCs, deiner Crews und Welten, die Adresse des Speichers deiner Crew, Steam-Namen und die Namen, die du deinen
Welten gegeben hast, werden entfernt. Einladungslinks, Schlüssel und Cloudflare-Tokens kommen gar nicht erst ins
Protokoll. Deine Speicherstände, die Dateien des Spiels und der Name deines PCs werden nie gesendet.

Sentry (siehe unten) sieht deine Internetadresse, wenn eine Meldung ankommt, wie jeder Server. Jede Meldung sagt ihm,
dass er diese Adresse nicht verwenden soll.

Wer es bekommt und wie lange
----------------------------

Meldungen gehen an die Person, die Dirt Town Sync macht, um Probleme zu finden und zu beheben und um zu entscheiden, was
als Nächstes gebaut wird. Sie werden bei Sentry (Functional Software, Inc., USA) in dessen EU-Region (Frankfurt,
Deutschland) gespeichert und dort nach spätestens 90 Tagen gelöscht. Ohne dein Zutun wird nichts gesendet: du drückst
auf „Senden“ oder wählst bei Absturzberichten „Immer senden“. „Nie“ stoppt Absturzberichte ab sofort.

Um eine Kopie einer gesendeten Meldung zu bekommen oder sie löschen zu lassen, sende aus der App eine Meldung dazu und
gib die Meldungsnummer an, die Dirt Town Sync nach dem Senden gezeigt hat (8 Buchstaben und Ziffern). Gib einen Kontakt an,
wenn du eine Antwort möchtest.

Suche nach einer neuen Version
------------------------------

Dirt Town Sync fragt beim Start und danach alle 6 Stunden bei GitHub (GitHub, Inc., USA) nach einer neueren Version seiner
selbst und lädt sie dort herunter, außer „Neue Versionen“ in den Einstellungen steht auf „Aus“. GitHub sieht deine
Internetadresse, wie bei jedem Download; sonst wird nichts gesendet.

Was auf deinem PC bleibt
------------------------

Die Einstellungen von Dirt Town Sync, seine Liste der Welten und Crews, sein Protokoll (dirttown-sync.log, etwa 1 MB, und
das davor) und die Absturzeinträge (30 Tage aufbewahrt) liegen in %APPDATA%\Dirt Town Sync. Die Schlüssel deiner Crews
liegen in der Windows-Anmeldeinformationsverwaltung.
