# avro-tsf

The Windows text service for Avro Bengali. It is a TSF (Text Services
Framework) IME: Windows loads `avro_tsf.dll` into any application that accepts
input, the DLL turns keys into one `Edit` through `avro-core`, and the shell
applies that edit to the document as a composition. No text is decided here;
`crates/avro-core` owns every rule (`docs/DECISIONS.md` R-D23, R-D30, R-D31).

## Install

Windows only lists a text service that is registered machine-wide, so the
installer needs one elevation prompt:

```powershell
powershell.exe -File crates/avro-tsf/scripts/install.ps1
```

The script runs under Windows PowerShell: the `Get-WinUserLanguageList` and
`Set-WinUserLanguageList` cmdlets fail in PowerShell 7, and a `pwsh` start
hands the work over to Windows PowerShell by itself. Double-clicking
`crates\avro-tsf\scripts\install.cmd` does the same.

It builds the 64-bit and 32-bit DLLs, copies them into `System32` and
`SysWOW64`, registers both, makes Avro the default Bengali profile, and adds
the profile to the Bengali (Bangladesh) keyboard list. Skip the build with
`-SkipBuild` when the DLLs are current.
Remove everything with:

```powershell
powershell.exe -File crates/avro-tsf/scripts/install.ps1 -Uninstall
```

Registering by hand, after the DLLs are in the system directories, is the
usual pair:

```powershell
regsvr32 /s C:\Windows\System32\avro_tsf.dll
regsvr32 /s C:\Windows\SysWOW64\avro_tsf.dll   # 32-bit hosts
```

## Use

* `Win+Space`, or the input indicator on the taskbar, switches to
  *Avro Bengali*. The profile types Bengali while it is active. The check
  below reports the registered profile and switches the interactive session to
  it:

  ```powershell
  cargo run -p avro-tsf --example activate
  ```

  It marks the Avro profile for the current desktop, changes the current
  language to Bengali (`bn-BD`), and prints the active profile before and
  after the switch.
* There is no internal Bengali/English on-off switch. Windows selects the
  active profile with `Win+Space` or the taskbar input indicator; `Ctrl+Alt+B`
  is left to Windows and the application.
* `Escape` ends the word in progress without committing anything else.
  `Ctrl+Backspace` removes the word in progress as a whole. Ordinary Backspace
  removes one visible character at a time, including inside an open word.
* An open composition ends before the host acts on a shortcut or on a
  navigation key. `Ctrl+A`, `Ctrl+C`, `Ctrl+X`, `Ctrl+V`, `Left`, `Right`,
  `Home`, `End`, `Delete` and `Tab` commit the word in progress and then
  act on the committed text. The host keeps its insertion point at the
  composition start until it has processed the end of the composition, so the
  shell holds those keys back for a few milliseconds and hands them over once
  that is done; the application then behaves exactly as it does after any
  committed word. `Ctrl+Z` and `Ctrl+Backspace` cancel the composition
  instead: the visible word is removed, the application never sees the key,
  and the text committed before it stays untouched. Space commits the word and
  is written by the shell right after it, so the space never lands in front of
  the word. Every one of those keys is only the shell's while it has a word to
  finish: with no composition open, `Enter` and `Space` go straight to the
  application, untouched (R-D43). That is what makes `amar`, `Space`, `Enter`
  send a message in Telegram Desktop — the `Enter` after a `Space` is the
  application's key, and the space stays where it was written.
* The word in progress carries a display attribute: a dotted underline named
  as uncommitted input. Word draws it under the open word and drops it when
  Space commits the word; the text, font, size and colour of the document stay
  untouched, and the line takes the text colour, so it works in a light and a
  dark theme. The Windows 11 Notepad draws no display attribute for a
  third-party service, so there the word appears without the line. The value is
  written whenever a composition is open; the process's display attribute
  manager answers `E_FAIL` on this machine even for Microsoft's own attribute,
  so probing it is not a test of what a host will draw (R-D34).
* Each TSF edit context keeps its own word and composition. Word's document
  body, header and other edit surfaces therefore do not share or overwrite one
  another's text.
* Win+Space switches the real TSF profile. English types literal ASCII;
  Avro Bengali types Bengali. The taskbar and the typing behaviour agree.
  Avro is installed as the persisted default profile for Bengali (Bangladesh).
  Other installed IMEs, including BornoTSF, remain enabled and can still be
  selected manually from the taskbar language menu. Windows records a manual
  selection as the current Bengali default, so selecting BornoTSF is respected;
  selecting Avro again restores Avro as the default.
* Every other shortcut, the Windows key and the function keys go to the
  application untouched. Dead keys stay with the keyboard: pressing one while
  Bengali is active leaves the accent pending for the next key instead of
  swallowing it.

## The word tables

Two JSON objects in `%APPDATA%\Avro` map ASCII keys to a Bengali word:

```json
{"bhalo": "ভালো", "amar": "অ্যাম্বার"}
```

* `autocorrect.json` is the user's own table. The service only reads it. An
  entry is offered as a candidate row behind the word the composition shows and
  the raw keys, and is committed only when the user moves the highlight onto
  it: Space and Enter never take it for them (R-D39).
* `picks.json` is written when a candidate row is committed. The word the user
  chose is offered again in the list for those keys, below the preedit and the
  raw keys, but the list still opens on the preedit — a pick is remembered, not
  re-applied (R-D39).

Both files are optional, a broken file reads as an empty table, and the folder
is the one the Pascal Avro keeps its data in, so an existing
`autocorrect.json` works as it is (R-D36). The tables are read when the
profile is activated; a pick is written straight away.

### Choosing the theme

`%APPDATA%\Avro\settings.json` holds the one setting the card reads:

```json
{"theme": "auto"}
```

`"auto"` follows Windows' application light/dark setting, and `"light"` or
`"dark"` pin the card regardless. The file is optional; a missing file, another
key or a value the shell does not know all mean `"auto"` (R-D41). The card
picks up the setting on the next word typed, and toggling Windows between light
and dark repaints it immediately — neither needs a restart.

## Manual checklist

The workspace tests cover the planners and the platform helpers, not a live
text framework. Before calling the shell done, in Notepad, Word and a Chromium
browser:

1. Switch to *Avro Bengali* and type `ami` — the composition shows
   `আমি` and Space/Enter commits it.
2. Type a word, then click into another window mid-word: the composition ends
   and nothing is lost or duplicated.
3. Switch to the US keyboard with `Win+Space`, type `test` — literal ASCII;
   switch back to Avro Bengali with `Win+Space`, type `test` — Bengali.
4. `Ctrl+Z` after a commit undoes the whole word once, not one letter.
5. `Escape` with a word in progress leaves the document unchanged.
6. Alt+Tab and Win+Space still work; no shortcut is swallowed.
7. Caps Lock, Shift+letter, the numpad and `Ctrl+A`/`Ctrl+V` behave as in any
   other IME.
8. A 32-bit text service host (a 32-bit WPF text box is one) types the same
   text as a 64-bit one and draws the same composition style. Testing through
   `C:\Windows\SysWOW64\notepad.exe` does not exercise the 32-bit build: on
   Windows 11 that file only launches the packaged 64-bit Notepad.
9. In Word, type in the document body, move into the header, and type again.
   Both words must remain intact and independent.
10. Type `amar` in Word, once after switching to Avro in the taskbar and once
    with Word started while Avro was already the active method. Word draws a
    dotted underline under the open word in both cases and Space removes it;
    Notepad draws the same line.
11. Type two words separated by Space, then press Backspace twice. The second
    word and its Space must be deleted by the host without losing the first.
    Inside an open word, one Backspace must remove exactly one visible
    character. After deleting it, type another letter and verify that the
    deleted character does not return.
12. Press Win+Space from Avro Bengali to English, type `ami` (literal ASCII),
    then Win+Space back to Avro and type `ami` (Bengali).
13. Type `bangla` and press Space: the space follows the word, never in front
    of it. Repeat the same check in Word and in a Chromium browser.
14. Type `bangla` and press `Ctrl+V`: the pasted text follows the committed
    word. Type `bangla`, press `Left`, and check that the caret sits after
    the committed word.
15. Type `bangla` and press `Ctrl+Z`: the visible word disappears and the
    text committed before it stays. The same with `Ctrl+Backspace`.
16. Type `amar` in Word, Notepad and a WPF text box: a list opens under the
    caret with the dictionary words for the keys (`আমার`, `অ্যাম্বার`), the
    first row highlighted. Type another letter and the list moves with the
    caret and grows with the word.
17. The list always opens on its first row, and that first row is always the
    word the composition under the caret shows: type `am`, keep typing to
    `amar`, and `আমার` — not `আমারই` — stays highlighted while the document
    reads the same thing. Nothing is selected for you; only your own Down/Up,
    a wheel notch, a page dot or a click moves the highlight. In the same list
    press Down twice: the highlight moves and wraps to the first row, and
    typing a letter that keeps the same words keeps the chosen row. Enter
    commits the highlighted word, closes the list, and then reaches the host,
    so a chat box sends the message and an editor starts the next line; Space
    commits the word the composition shows, and commits the highlighted row
    once an arrow, a wheel notch or a dot moved the highlight (item 19).
    Clicking a row commits that row and the document keeps the focus. In Word
    the click is handed to a queued edit session, because Word refuses a
    synchronous one from a window procedure. A keyboard commit, a click and a
    number key are the same edit: the whole word the document shows is replaced
    and the composition ends in that one session, so Space writes its own space
    with the row and the host never types a second one. Moving the highlight
    rewrites the word in the document, so `amar` and five Downs leave
    `আমহাঁড়ি ` and never `আমহআমহাঁড়ি `.
18. Press Escape with a word in progress: Notepad, Word and a WinForms box drop
    the open word and the list. A WPF text box never hands Escape to a text
    service, so there the list stays until a boundary key arrives.
19. Type `amar` and, with `আমার` underlined and the list open, click somewhere
    else: before the word, on empty document space, on another chat in the
    Telegram sidebar, or in a different application. The word commits, the
    underline goes, and the list disappears **before** the click lands, so the
    caret or the chat switch happens on committed text and no card is left
    floating over the next widget. The click itself is not swallowed. This is
    what a single-window application (Qt, Chromium/Electron) needs: it reports
    neither a Win32 focus change nor a composition end, and the click is the only
    warning the service gets (R-D45). Clicking a row or a page dot inside the list
    still selects, and Word's own commit-on-click is not done twice.
20. Put `{"bhalo": "ভালো"}` in `%APPDATA%\Avro\autocorrect.json`
    and type `bhalo`: the list is `1 ভাল`, `2 bhalo`, `3 ভালো`, … Space commits
    `ভাল ` — the word the composition shows — because nothing is picked for the
    user; two Downs then Space commits `ভালো `. Type `amar`,
    click `অ্যাম্বার` in the list: `%APPDATA%\Avro\picks.json` gains
    `"amar": "অ্যাম্বার"`, the next `amar` still opens on `আমার` and offers
    `অ্যাম্বার` a few rows down, and Down + Space or Enter commits
    `অ্যাম্বার`. `Tab` keeps the transliteration, and both tables are read when
    the profile is activated, so a file edited while it is active applies to
    the next activation.
21. Type `ami`, `a` or `Avro` in Word: row two is always the keys exactly as
    typed — `২ ami`, `২ a`, `২ Avro`, case and punctuation preserved — whatever
    the prefix spells. `2` on the number row, one Down, a click or a wheel notch
    reaches it, and choosing it commits the English text in place of the whole
    preedit, with no Bengali left behind. This row is phonetic-only: switch to
    Probhat or Jatiya and the list never offers ASCII (R-D40).
22. In Telegram Desktop or a browser chat box, type a word so the list is
    open and press Enter once: the message is sent with the highlighted word.
    In Notepad the same Enter starts a new line after the committed word.

23. The card shows six rows a page, each with its number, and a rail of page
    dots on its right once the list has more than one page. `PageDown` and
    `PageUp` flip a page, the mouse wheel over the card does the same, clicking
    a dot jumps to that page, and the number row `1`–`6` commits the row with
    that number on the page being shown. The wheel is taken from the host by a
    `WH_GETMESSAGE` hook that exists only while the card is visible, so Word
    neither scrolls the page nor drops the list under the cursor; the hook acts
    on the pass that removes the message (a `PM_NOREMOVE` peek runs it too and
    must not page anything), so one notch is one page — `1 -> 2 -> 3` down and
    `3 -> 2 -> 1` up, never `1 -> 3`. A precise touchpad's fractions add up to
    one notch before a page flips, a burst inside one message still moves only
    one page, and the card clamps at the first and last page instead of
    wrapping. A card with a single page leaves the wheel to the document. A
    wheel notch and a dot move the highlight onto the new page too, so an
    arrow key after them steps from the row you can see instead of jumping
    back to the page you left. A page with one or two rows grows the card until
    the whole dot stack fits (a list of many pages never clips its rail), and
    the card is as wide as the words it shows: type `a`, then a long compound
    word, and watch it widen instead of clipping. The card is painted by
    `avro-ui` and only blitted here, so it looks the same on every platform
    that hosts that crate (R-D38).

## Known limits

* One profile (Avro Phonetic); the fixed-layout engines are reachable through
  the engine but have no profiles of their own yet.
* No settings UI and no language-bar button. The taskbar language flyout
  uses the Windows built-in Bengali `বর্ণ` indicator for the profile.
* The candidate window draws what `Session::suggestion` returns: the
  transliteration the composition shows first, the raw keys as typed second
  (phonetic mode only, R-D40), then the user's autocorrect entry for the keys,
  then the `upodesh` dictionary words for the typed keys and `emojicon`'s emoji,
  ranked by distance from the transliteration. The
  first row is what Space and Enter commit, and nothing else is picked for the
  user (R-D39). The tables behind the autocorrect entry and the picks are two
  files in the profile (R-D36).
* A host that connects to neither TSF nor IMM (a custom-drawn editor, many
  games) receives no input from the text service at all, and nothing in the
  service can change that. Every host checked so far draws the open word with
  the dotted style: Word, a WPF text box, Notepad and a WinForms text box.
  The exact look of that line is the host's choice, not the service's.
* On a secure desktop the framework reports the state through the activation
  flag and the service publishes it through
  `GUID_COMPARTMENT_KEYBOARD_DISABLED`; Word answers `E_UNEXPECTED` for that
  compartment, so the write is best effort and the framework's own handling of
  the flag is what keeps the service off that desktop.
* The keys a commit hands back to the host are sent as synthesized input
  after a short delay, because the host applies them to the right caret only
  once it has processed the end of the composition. If the focus moves to
  another window within that delay the key is dropped instead of being
  delivered to the wrong document.

## Layout

| File | What |
| --- | --- |
| `src/key.rs` | `KeyEvent` from a Win32 virtual key, character and modifier state |
| `src/plan.rs` | `Edit` and the open composition → the exact TSF range operations |
| `src/store.rs` | The autocorrect table and the picks file in the user's profile |
| `src/windows/service.rs` | `ITfTextInputProcessorEx`, the key sink and the edit session |
| `src/windows/candidates.rs` | The layered candidate card: blits the `avro-ui` bitmap, forwards mouse and key events |
| `src/windows/display.rs` | The `TF_ATTR_INPUT` style the open composition carries |
| `src/windows/registration.rs` | COM class, categories and language profile, machine or per-user |
| `scripts/install.ps1` | Build, copy, register, add to the keyboard list |

