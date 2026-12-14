Dirt Town Sync: privacy
=======================

Dirt Town Sync runs on your PC. It reads the game's log and save files, and it sends your crew's worlds only to the
crew's own storage, for example in the Cloudflare account of the person who started the crew. It keeps its own log on
your PC.

Nothing is sent to the person who makes Dirt Town Sync unless you send a report or allow crash reports.

A report you send
-----------------

When you press Send in “Report a problem or idea” (in Settings or the tray menu), Dirt Town Sync sends:

- whether it is a problem or an idea, the text you wrote, and the contact you gave, if any;
- Dirt Town Sync's version and your Windows version;
- if “Include diagnostics” is ticked: the diagnostics the dialog shows you before you send. They say whether the game
  was found, its version, Steam build and language, how many crews you are in and what storage they use, how many
  worlds you have and how many are shared, your settings, and the last 200 lines of Dirt Town Sync's own log.

A crash report, if you allow it
-------------------------------

If Dirt Town Sync crashes or runs into an error, it writes a crash record on your PC. At the next start it shows you
the record and asks whether to send it (“Crash reports” in Settings: Ask after a crash, the default; Always send;
Never). A crash report holds the error's message, where in Dirt Town Sync's code it happened, Dirt Town Sync's and
Windows' versions, and the last 50 lines of its own log.

What is never sent
------------------

In everything that is sent, your Windows user folder is written as %USERPROFILE%, and Steam account numbers, the IDs
of your PC, crews and worlds, your crew's storage address, Steam names and the names you gave your worlds are cut out.
Invite links, keys and Cloudflare tokens are never written to the log at all. Your saves, the game's files and your
PC's name are never sent.

Sentry (below) sees your internet address when a report arrives, as any server does. Each report tells it not to use
that address.

Who receives it, and for how long
---------------------------------

Reports go to the person who makes Dirt Town Sync, to find and fix problems and to decide what to build next. They are kept
with Sentry (Functional Software, Inc., USA) in its EU data region (Frankfurt, Germany), and deleted there after at
most 90 days. Nothing is sent without your say: pressing Send, or choosing “Always send” for crash reports. “Never”
stops crash reports from then on.

To get a copy of a report you sent, or to have it deleted, send a report from the app saying so and quote the report
ID Dirt Town Sync showed after sending (8 letters and digits). Leave a contact if you want an answer.

Checking for a new version
--------------------------

Dirt Town Sync asks GitHub (GitHub, Inc., USA) for a newer version of itself at start and every 6 hours, and
downloads it from there, unless “New versions” in Settings is Off. GitHub sees your internet address, as with any
download; nothing else is sent.

What stays on your PC
---------------------

Dirt Town Sync's settings, its list of worlds and crews, its log (dirttown-sync.log, about 1 MB, and the one before
it) and crash records (kept 30 days) are in %APPDATA%\Dirt Town Sync. The keys of your crews are in Windows'
Credential Manager.
