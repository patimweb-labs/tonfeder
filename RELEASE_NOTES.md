# Tonfeder 0.7.1

Eine Fehlerbehebung für Linux. Unter macOS und Windows ändert sich nichts.

- **Diktate landen auch im Terminal.** Die kleine Anzeige beim Diktieren nimmt der Ziel-App nicht mehr den Fokus weg.
- **Einfügen ohne Zusatzdienst.** Unter Wayland drückt Tonfeder die Tasten selbst, sofern es auf `/dev/uinput` schreiben darf. Sonst braucht es wie bisher `ydotool` mit laufendem `ydotoold`.
- **Umschalt+Einfg statt Strg+V**, damit es in Terminals und in anderen Apps gleich funktioniert. „Automatisch“ fügt unter Wayland jetzt immer ein, statt in Terminals zu tippen.

**Mittlere Maustaste als Diktiertaste:** Linux fügt beim Mittelklick markierten Text ein, der dann vor dem Diktat steht. Unter KDE hilft es, in den Systemeinstellungen das Einfügen per Mittelklick abzuschalten und sich neu anzumelden. Oder nimm eine andere Taste.
