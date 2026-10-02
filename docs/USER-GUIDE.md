# Buster user guide

Buster finds files and folders on your computer instantly and helps you clean up duplicates. This guide covers everything in the app. For installation and a feature overview, see the [README](../README.md).

## Contents

1. [Getting started](#getting-started)
2. [First-run setup](#first-run-setup)
3. [The main window](#the-main-window)
4. [Searching](#searching)
5. [Typing filters](#typing-filters)
6. [Searching inside files](#searching-inside-files)
7. [Narrowing a search](#narrowing-a-search)
8. [Saved and recent searches](#saved-and-recent-searches)
9. [When nothing matches](#when-nothing-matches)
10. [Filtering by type, size and date](#filtering-by-type-size-and-date)
11. [Views, thumbnails and the preview pane](#views-thumbnails-and-the-preview-pane)
12. [Working with results](#working-with-results)
13. [The quick search bar](#the-quick-search-bar)
14. [File types](#file-types)
15. [Finding duplicates](#finding-duplicates)
16. [Largest files](#largest-files)
17. [Choosing what to index](#choosing-what-to-index)
18. [Checking what Buster knows](#checking-what-buster-knows)
19. [Drives](#drives)
20. [Starting with Windows, the tray and the shortcut](#starting-with-windows-the-tray-and-the-shortcut)
21. [The background service](#the-background-service)
22. [Settings](#settings)
23. [Menus and shortcuts](#menus-and-shortcuts)
24. [Troubleshooting and FAQ](#troubleshooting-and-faq)
25. [Uninstalling](#uninstalling)

## Getting started

1. Install Buster from the [latest release](https://github.com/KaZuN00B/Buster/releases/latest) (or run the portable `Buster-portable-x64.exe`). The files are not code-signed yet, so Windows SmartScreen shows a warning: choose **More info**, then **Run anyway**. Compare the download with `SHA256SUMS.txt` from the release page if you want to be sure it is intact.
2. Start Buster. Reading the NTFS master file table needs administrator rights. If Buster was started normally you see a screen with two choices: **Install the Buster service** (one Windows prompt, then Buster never needs administrator rights again; see [The background service](#the-background-service)) or **Restart as administrator** (every time).
3. The first time, a [setup wizard](#first-run-setup) asks what to index and how Buster should look and behave. You can skip it to index everything.
4. Buster then shows **Building your index** with a progress bar. On a typical SSD this takes a few seconds per million files. When it finishes Buster lists every file and folder you chose to index, in name order.

This happens **once**. Buster saves its index when it closes, so the next start shows your files in about a tenth of a second and catches up on whatever changed while it was closed. While it runs it keeps itself current: new, renamed and deleted files appear within a fraction of a second, with no need to refresh.

## First-run setup

The first time Buster starts it shows a short wizard. Nothing is scanned until you finish it, so your choices apply from the start. **Skip setup and index everything** on the first page uses the defaults.

| Step | What you choose |
|---|---|
| Welcome | What the wizard does. |
| What to index | Everything, or only the folders you choose; folders to skip; skip lists. See [Choosing what to index](#choosing-what-to-index). |
| Drives | Which drives are included, and whether removable and network drives count. |
| Look and feel | Theme, accent color, row density, default view (details or thumbnails), preview pane. The window changes as you choose. |
| Behavior | Start with Windows, start in the tray, keep running in the tray when you close the window, a global shortcut, hidden and system files. |
| Review | A summary with a **Change** link for each part, then **Start indexing**. |

Nothing is saved until the last step. Run the wizard again any time from **Tools → Setup wizard** (or **Settings → Data**); it starts with your current choices and **Esc** closes it without changing anything.

## The main window

| Area | What it does |
|---|---|
| Search box (top) | Type to search. Results update on every keystroke. |
| Header buttons | Find duplicates and Settings. |
| Toolbar | **Type** dropdown, active filter tags, **size** and **date** filters, **sort** menu, view buttons, thumbnail size slider, preview pane toggle. |
| Results | The list or thumbnail grid. Only the rows you can see are drawn, so millions of results stay smooth. |
| Preview pane (optional, right) | A large preview (the start of the text for text files) and details of the selected file, with Open, Show in folder and Copy path. |
| Status bar (bottom) | How many files are indexed and on which drives, how many results match, how long the search took, and how long a keystroke took to appear on screen. |

## Searching

- Type part of a name. Matching ignores upper and lower case and finds the text anywhere in the name.
- **Several words** must all be in the name: `report 2025 pdf`.
- **A word with a backslash** is matched against the whole path: `users\ .png` finds PNG files somewhere under a `users` folder; `projects\buster\ readme` finds files named readme inside `projects\buster`.
- **Quotes** keep a phrase together: `"annual report"` finds that exact text (with the space) in a name.
- **Leave a word out** with `!`: `report !draft` finds names with report but not draft. `!\archive\` leaves out anything under a folder named archive.
- **Either of two** with `|`: `invoice|receipt` finds names with either word.
- **Patterns** with `*` (any run of characters) and `?` (one character) match the whole name: `*.pdf` finds every PDF, `report*` names that start with report, `?-final.txt` one character then `-final.txt`. Combine them: `*.jpg|*.png !thumb*`. Windows does not allow `* ? | "` in file names, so these never clash with a real name.
- **Regular expressions** with `regex:` match anywhere in the name, ignoring case: `regex:^IMG_\d{4}\.jpg$`. Put the expression in quotes if it contains a space: `regex:"^my (doc|file)"`. `!regex:...` leaves out matches. A broken expression says what is wrong instead of listing anything.
- An empty search shows everything.
- **Esc** clears the search and returns to the full list.

## Typing filters

Next to plain words the search box understands filters written as `key:value`. Each one turns into a chip under the box (click it to remove it) and works together with the Type, size and date menus. Everything you type must hold at once.

| Type this | It means |
|---|---|
| `kind:pdf` | Only PDFs. Also `photos`, `videos`, `audio`, `word`, `excel`, `ppt`, `code`, `archives`, `apps` and `folders`. Join several with commas: `kind:pdf,word`. |
| `ext:epub,mobi` | Only these extensions. |
| `size:>10mb` | Larger than 10 MB. Also `<100kb`, `>=1gb`, `1mb..5mb` and `empty`. |
| `modified:7d` | Changed in the last 7 days. Also `today`, `yesterday`, `thisweek`, `lastmonth`, `thisyear`, `2h`, `3w`, `6m`, `1y`. Dates work too: `2025`, `2025-03`, `2025-03-14`, `2025-01..2025-03`, `>2025-06` (after) and `<2025-06` (before). For ages, `>1y` means older than a year. Short form `dm:`. |
| `created:2025` | The same for the creation date. Short form `dc:`. |
| `in:downloads` | Inside a folder with this name, anywhere on the drive. `in:"my docs"` and `in:D:\Work` work too. |
| `content:invoice` | Files that contain this text (needs Settings, General, Search inside files; see [Searching inside files](#searching-inside-files)). |
| `is:hidden` | Files with an attribute: `hidden`, `system`, `readonly`, `compressed`, `encrypted`, `link`, `cloud` (only in the cloud, for example OneDrive files that are not downloaded), `local`, `folder` or `file`. A `!` in front reverses it: `!is:hidden`. |

While you type, Buster offers completions under the box and **Tab** takes the first one. With an empty box it shows a few filters to try. A filter it cannot read appears as a dashed chip that says why. Example: `invoice kind:pdf modified:thisyear in:documents`.

## Searching inside files

Buster normally matches names and paths. With **Settings → General → Search inside files** turned on you can also look for text *inside* files: `content:invoice` finds text and code files that contain the word invoice, ignoring case. `content:"net 30"` looks for a phrase, and several `content:` filters must all be in the file.

How it works, and what to expect:

- Buster reads the files from the disk while the search runs, a few at a time. Results appear as they are found, the status bar shows how many files have been read, and **Stop** ends the search with what was found so far. Each hit shows the line where the text was found, next to the name (hover for the line number, how many times the text occurs in the file, and the whole line). Nothing is stored and nothing needs keeping up to date, but it takes seconds rather than milliseconds.
- The rest of your search narrows which files are read, so make it as specific as you can: `content:invoice kind:code in:projects modified:1y` reads far fewer files than `content:invoice` alone. A search that finds nothing by name still reads every candidate.
- By default it reads text and code files up to 2 MB (the same kinds as the Text and code type, plus CSV, SVG, logs and similar). Name a type yourself (`ext:docx`, the Type menu) to read other extensions; a file that looks binary is always skipped, and so are Word, PDF and Excel files, which are not plain text.
- Folders that hold packages, caches and system files (`node_modules`, `.git`, `.cargo`, `site-packages`, `AppData`, `Windows`, `Program Files` and similar) are not read, unless your search names a folder (`in:`, or a path with a backslash).
- UTF-8 and UTF-16 text are understood.
- Results come in the order they are found, so sorting does not apply while a search inside files is the current one. Changes on the disk do not restart it.
- The quick search bar does not search inside files: press Alt + Enter to continue in the main window.
- It is off by default because it reads many files. While it is off, `content:` says so.

## Narrowing a search

You remember roughly where a file was, or what kind it was, but not its name. Press the **Narrow** button in the toolbar (the sliders icon) and Buster shows where the current results are:

- **Folders** that hold the most of them, with the number of matches in each,
- the **Types** of the matches (PDF, Photos, Word ...),
- the **years** the files last changed.

Click one and it is added to the search box as a filter (`in:"C:\Users\me\Documents\Taxes"`, `kind:pdf`, `modified:2023`), so the results narrow and you can see, and remove, what you chose. The numbers follow the search as you type.

## Saved and recent searches

- With an empty search box, click into it: Buster lists your **saved** searches (starred) and your **recent** ones above the filter examples. Click one to run all of it. The little x next to a recent search forgets it; **Clear** forgets them all.
- The **star** at the right end of the search box saves the current search (the words, the Type, size and date menus, everything) so you can run it again from the list. Click the star again to remove it.
- **Alt + Up** and **Alt + Down** walk through your recent searches without opening the list (the quick bar does the same).
- A search counts as "recent" when its results stay on screen for a moment, or when you open or copy something from it. Searches are kept on this PC in `settings.json`. Turn **Settings → General → Remember my searches** off to keep none (the list is erased); saved searches stay until you remove them.

## When nothing matches

When a search finds nothing Buster does not leave you with an empty list. It counts what a few relaxed versions of the search would find and offers them as buttons: "without “final”: 14", "without size:>1mb: 31", "including hidden and system files: 2". It also lists what you told Buster to leave out of the index (folders you excluded, AppData, drives that are off), with a link to change it. The status bar shows the same: **leaving out ...** next to the file count opens the indexing settings.

## Filtering by type, size and date

All filters combine with each other and with your search text.

- **Type** dropdown: tick any of Folders, Photos, Videos, Audio, PDF, Word, Excel, PowerPoint, Text and code, Archives, Apps, and your own types. Selected filters appear as tags beside the button; click a tag to remove it. **All files** or **Clear** resets the type filter. **Browse all file types…** opens the [file type catalog](#file-types).
- **Size**: any size, over 1 MB, 10 MB, 100 MB or 1 GB, or under 100 KB. Folders are never matched by a size filter.
- **Date** (last modified): any date, today, last 7 days, last 30 days, last year, or older than a year.
- **Sort**: Default (name order for the full list, index order for text searches), Name, Path, Size or Modified, ascending or descending, or **Best match**: names equal to your words first, then names that start with them, then words that start with them, then everything else; inside each group files outside Windows, Program Files, AppData and similar folders come first, then shorter names, then newer files. Clicking a column header in the details list does the same. Sorting by size or date covers the whole index, so "Size, descending" really shows your largest files first.

## Views, thumbnails and the preview pane

- **Details** shows a table with name, path, size and modified date. Choose which columns appear in Settings.
- **Thumbnails** shows a grid of previews. Photos, videos and PDFs show their content; other files show their type icon. Word and Excel files show a content preview when Microsoft Office's thumbnail handler is installed and the file contains one.
- **Resize like Explorer:** hold **Ctrl** and scroll the mouse wheel (or pinch on a trackpad) over the results. Thumbnails grow and shrink from 16 to 320 px; below 40 px the view switches to the details list. **Ctrl +**, **Ctrl −** and **Ctrl 0** do the same from the keyboard, and there is a slider in the toolbar.
- **Preview pane** (Ctrl + P): a large preview of the selected item, its full path, size and date. For a text or code file the preview is the start of the file's text (the first 64 KB); after a search inside files the searched words are marked and the first one is in view. Files that look binary keep their icon, and files that are only in the cloud (OneDrive and similar) are never opened by the preview or by search inside files, so nothing is downloaded behind your back.

## Working with results

| Action | How |
|---|---|
| Select | Click a row or tile, or use the arrow keys while the search box is focused |
| Open | Double-click, or press Enter |
| Show in Explorer | Ctrl + Enter, or the folder button on the row |
| Copy path | Ctrl + Shift + C, or the copy button on the row |
| Choose several | Ctrl + click adds or removes a row; Shift + click or Shift + Arrow chooses a range |
| Copy the chosen files, paths or names | The bar that appears above the status line, or right-click |
| Windows menu | Right-click, **Windows menu…**, or Shift + F10 (or the Menu key) on the chosen rows: the same menu Explorer shows (Open with, Send to, Properties, and entries from programs such as 7-Zip). Delete, Cut, Rename and Create shortcut are hidden unless you turn on Settings, General, **Rename and delete files** |
| Rename or delete (opt-in) | With Settings, General, **Rename and delete files** on: right-click, **Rename** (F2) or **Delete** (Ctrl + Delete). Delete moves the chosen items to the Recycle Bin after you confirm. A folder goes with everything inside it |
| Run your own action | Right-click, then the action's name. Actions are made in Settings, **Actions** (see below) |
| Drag files out | Press on a result and drag it into Explorer, an email, a chat or any program that takes files. If several results are chosen and you drag one of them, all of them go. Dropping copies the file (or links it); moving is only offered when Settings, General, **Rename and delete files** is on. Results from different folders: only those in the first chosen result's folder travel together when Windows cannot combine them |
| Pin a file or folder | Right-click, or the Pin button on the selection bar. Pinned items live under Tools, Pinned and recent files |
| Export every result | The Export button: copy or save all results (up to 200,000) as paths or as a CSV file |

**Copy files** puts the files themselves on the clipboard, so Ctrl + V in Explorer, an email or a chat window pastes them (Explorer copies them, it does not move them). The CSV has the columns Name, Path, Size, Modified (UTC) and Type, in the order of your results, and opens in Excel with accents intact.

**Pinned and recent files** (Tools menu): the files you pinned, in the order you pinned them (up to 100), and the last 30 files you opened from Buster, newest first (from the main window or the quick bar). Click one to open it, **Show** reveals it in Explorer, **Unpin** removes a pin, **Clear** forgets the recent list. A file that has been deleted or moved is shown dimmed. Recent files follow Settings, General, **Remember my searches**: while it is off nothing is recorded, and turning it off erases the list. Both lists are kept on this PC in `library.json` next to `settings.json`.

**Actions** (Settings, Actions) start a program of your choice on the chosen files. Each has a name (what the right-click menu shows), a program (a name found on the PATH such as `code`, or a full path) and arguments. In the arguments `{path}` is the full path, `{name}` the file name, `{dir}` its folder and `{line}` the line a search inside files found its text on (1 for other searches); words in double quotes stay together, and a path with spaces is always passed as one argument. With empty arguments the file's path is used. Buster starts the program once for each chosen file, up to 10 at a time, in the file's folder, and does not wait for it. Examples: name `Edit in VS Code`, program `code`, arguments `-g {path}:{line}` (opens a content hit at its line); name `Terminal here`, program `wt`, arguments `-d "{dir}"`. Actions are programs you set up yourself, so only add ones you trust.

Unless you turn on **Rename and delete files** (Settings, General; off by default), Buster itself never changes files from the results list. With it on, **Rename** (F2) renames one item in its own folder and refuses a name that already exists or that Windows does not allow; **Delete** (Ctrl + Delete) asks first and then moves up to 200 items to the Recycle Bin, where you can restore them. The same switch stops the Windows menu hiding its own Delete, Cut, Rename and Create shortcut. The Windows menu is Windows' own: by default it hides Delete, Cut, Rename and Create shortcut (entries that other programs add, such as a bulk renamer, are theirs and stay). With several files from different folders Windows can only build the menu for the first one. Apart from that opt-in, the only feature that removes files is the duplicate finder, described below.

## The quick search bar

The quick search bar is a small box that opens above whatever you are doing, so you can find a file without switching windows. Set a shortcut in **Settings → General** (or in the setup wizard) and Buster opens the bar when you press it. Press the shortcut again, press **Esc**, or click anywhere else to close it. It can also be started from the tray menu, from **Tools → Quick search bar**, or from the command line with `Buster.exe --quick` and `Buster.exe --query "kind:pdf invoice"`.

The bar shows the best matches first (the same order as **Sort: Best match**), at most eight rows, and understands the same [typed filters](#typing-filters).

While the box is empty it lists your pinned files and the files you opened lately (up to five of each, only those still on disk); the arrow keys, **Enter** and **Ctrl + Enter** work on them as on results. See [Working with results](#working-with-results) for pinning.

| Key | What it does |
|---|---|
| ↑ / ↓ | Move the selection |
| Enter | Open the selected file or folder |
| Ctrl + Enter | Show it in Explorer |
| Shift + Enter | Copy its full path and close the bar |
| Alt + Enter | Continue in the main window with the same search |
| Tab | Complete the filter being typed |
| Esc | Close the bar |

The bar remembers your last search and selects it, so typing starts a new one. It opens on the screen where the mouse is. After ten minutes without use Buster closes its window to give back about 100 MB of memory; opening it again takes a fraction of a second. **Settings → General → Shortcut opens** can send the shortcut to the main window instead.

## File types

**Tools → File types** (Ctrl + T) lists every extension found on your drives with the number of files and their total size. Use it to see what is taking space or to find a type you did not know you had.

- **Show** next to an extension filters the results to just that extension.
- Tick several extensions, type a name, and choose **Create type** to save them as your own type, for example "Ebooks" with `epub`, `mobi`, `azw3`. Your types appear in the Type dropdown.
- **Settings → File types** lets you hide built-in entries you never use, and edit or delete your own types. Extensions can be written with or without the dot and are case-insensitive.

## Finding duplicates

Open **Tools → Find duplicates** (Ctrl + D) or use the header button.

1. Choose how to match:
   - **Same name and size (copies)**: almost certainly identical files. This is the default.
   - **Same name only (versions)**: files with the same name but different sizes, such as several versions of a document.
2. Optionally set a minimum size, or tick **Include system and developer folders** to also look inside Windows, Program Files, AppData, `node_modules`, `.git` and similar folders (off by default, because those hold many legitimate duplicates).
3. Click **Find duplicates**. Buster compares names and sizes from its index, so nothing is read from disk and it takes well under a second even for a million files. Hard links to the same file are not counted as duplicates.
4. Each group lists its copies, **newest first** and marked **Newest**. The summary shows how much space you can reclaim. The list shows the 2,000 groups that would free the most space.
5. Choose what to remove:
   - **Select all older copies** ticks every copy except the newest in every group.
   - **Keep newest only** does the same for one group.
   - Or tick individual files. You cannot tick the last remaining copy of a file: one copy always stays.
6. **Verify contents** (per group) reads every copy and compares SHA-256 hashes, then shows **Identical contents** or **Contents differ**. Use it when you want to be completely sure, especially in "same name only" mode.
7. Click **Move N to Recycle Bin**, read the confirmation, and confirm. Files go to the Recycle Bin, so you can restore them from there. A file that changed since the scan is skipped and reported, and Windows asks before permanently deleting anything on a drive that has no Recycle Bin.

## Largest files

**Tools → Largest files** sorts the whole index by size, biggest first. Combine it with the Type filter (for example Videos) or a folder in the search box (`downloads\`) to see what is taking space in a particular place.

## Choosing what to index

Open **Settings → Indexing** (or the wizard's second step).

- **Everything (recommended)** indexes every file and folder on the drives you included.
- **Only the folders I choose** indexes just those folders. Use **Add folder…** to pick one with the Windows folder dialog, or the one-click buttons for Documents, Desktop, Downloads, Pictures, Music and Videos. A drive with none of your folders is skipped. Files outside the chosen folders do not appear in any search, the duplicate finder or the file type list.
- **Skip these** leaves out whole kinds of folders wherever they are: *Windows and program files* (the Windows, Program Files and ProgramData folders at the top of a drive), *App data* (every AppData folder), and *Developer folders* (`node_modules`, `.git`, `__pycache__`, `.cache`). These shrink the index and keep search results free of clutter.
- **Never index these folders** lists folders to leave out, including everything inside them. It works in both modes, so you can index `D:\Work` but leave out `D:\Work\Archive`. If you try to leave out a whole drive, a whole user folder, or a folder that holds your Documents, Downloads, Videos and so on, Buster asks first, because everything inside would be missing from every search.
- **Never index these names** leaves out folders or files with the names you type, wherever they are, ignoring case: `target, .venv, Thumbs.db`.

The rules apply to the first scan and also to changes made later, so a file created in a skipped folder never appears. In Settings the rules are applied with **Apply and re-index**; Buster then rebuilds the index in the background (a few seconds on a fast SSD) and saves it. If you choose "only my folders" you must add at least one folder.

## Checking what Buster knows

- **Tools → Why isn't a file found…** Paste the full path of a file or folder. Buster answers in plain words: it is in the index (then a filter or the hidden-files setting is hiding it), it is left out by one of your rules (it names the rule and links to Settings → Indexing), it is not on the disk, its drive is not connected or still being scanned, or updates are paused.
- **Tools → Activity log** lists what the index did lately: scans, saved copies, drives added or removed, rule changes, pauses.
- **Pause live updates** (Tools menu, the tray menu, or the status bar chip) stops Buster reading changes, for a game, a build or a battery. Nothing is lost; it catches up when you resume. Pausing is not remembered across restarts.
- **Settings → Indexing → What fills the index** shows the folders with the most files. Click **Leave out** to add one to the list of folders never indexed, then **Apply and re-index**.

## Drives

- **Fixed NTFS drives** are read from the file table, which is why indexing is so fast.
- **Every other drive** (exFAT, FAT32, ReFS, USB sticks, SD cards) is walked folder by folder, then watched for changes. Walking is slower than reading the file table: about 100,000 items per second on a fast SSD, less on slow media.
- **Plug and unplug:** a drive you plug in is indexed within a few seconds; a drive you remove disappears from the results just as quickly.
- **Network drives** (mapped drives such as `Z:`) are **off by default** because indexing over a network can be slow. Turn them on in **Settings → Drives**. If the connection drops, the drive's files are removed from the index and come back when it reconnects.

**Settings → Drives** shows every drive with its state and file count. Untick a drive to leave it out of the index. A removable or network drive stays unticked and greyed out while its switch below the list is off.

## Starting with Windows, the tray and the shortcut

These options are in **Settings → General** and in the last wizard steps.

- **Start with Windows** opens Buster when you sign in, so the saved index is already up to date. Buster needs administrator rights to read the file table, so it uses a Windows scheduled task that runs with those rights; that is why there is no prompt at sign-in. The task is created when you switch the option on and removed when you switch it off or uninstall Buster. Turning it on needs Buster to be running as administrator.
- **Start in the tray** keeps the window hidden when Buster starts with Windows. Click the tray icon (or use the shortcut) to open it.
- **Keep running when I close the window** hides Buster in the tray instead of exiting, so reopening is instant and the index stays live. Use **Quit Buster** in the tray menu (or File → Exit) to exit.
- **Shortcut to open Buster** is a global shortcut that works from any program. By default it opens the [quick search bar](#the-quick-search-bar); **Shortcut opens** can choose the main window instead. The choices are: Ctrl + Alt + Space, Ctrl + Shift + Space, Ctrl + Alt + F, Ctrl + Shift + F or Win + Shift + F. If another program already uses the shortcut Buster says so and keeps the previous one.
- **One copy at a time.** Starting Buster again, from the Start menu or by double-clicking the program, brings the running copy to the front instead of opening a second one.
- **Show hidden and system files** is on by default. Switch it off to leave files and folders that Windows marks hidden or system out of the results.

## The background service

Reading every drive's file table needs administrator rights, which Windows only gives to a program through a prompt. **Settings → General → Background service → Install** (or the same button on the permission screen) installs a small Windows service after one prompt. From then on the Buster window runs as a normal user and gets its file list from the service: first start, saved-index checks and live changes all work as before, and if the service is stopped and started again the window picks up where it was.

- The service is the Buster program itself, started by Windows with `--service` as the system account. It only sends file names, sizes and dates, never file contents, and only answers four requests (ping, volume info, a full scan, follow changes).
- **Everyone who uses this PC can then search every drive through it, including file names in other people's folders.** On a PC that only you use, nothing changes in practice. If several people share the PC, keep the service off and use **Restart as administrator** instead.
- The service points at one copy of Buster. If you install it from a copy that you later move or delete, press **Install** again from the copy you keep ("Use this copy"). The installer and updates stop and restart the service around the file replacement.
- **Remove** in the same place deletes the service; uninstalling Buster does too.
- If the service stops while Buster runs, Buster shows the permission screen again and carries on by itself as soon as the service is back.
- **Start with Windows** still starts the full program with administrator rights through its sign-in task; that has no prompt either way.

## Settings

Open **Tools → Settings** (Ctrl + ,). Changes apply immediately, except the folder rules in Indexing, which apply when you press **Apply and re-index** because they rebuild the index.

| Tab | What you can change |
|---|---|
| Appearance | Theme (system, light, dark), accent color, row density |
| View | Default view and thumbnail size, preview pane, visible columns, default sort, the size of the text and buttons (80 to 200 %), file sizes in binary (KB, like Explorer) or decimal (kB) units, dates as date and time, date only or relative, and what a double click does (open, or show in Explorer) |
| File types | Hide built-in filters; create, edit and delete your own types |
| Indexing | Everything or chosen folders, skip lists, folders to leave out (applied with **Apply and re-index**) |
| Drives | Which drives are indexed; removable and network drives |
| General | Start with Windows, start in the tray, keep running in the tray, global shortcut, remembered searches, search inside files (with the largest file to read, more text file types, and whether to search caches and packages too), rename and delete, hidden files, the background service |
| Data | Settings file and saved index locations, run the setup wizard, re-index now, reset to defaults |

Settings are saved as plain JSON in `%APPDATA%\Buster\settings.json`. To keep them next to the program instead (for a USB stick install), create an empty file named `portable.flag` next to `Buster.exe`. You can edit or back up the file; invalid values are replaced by defaults when it is read, and a corrupt file is kept as `settings.json.bad`.

## Menus and shortcuts

| Menu | Items |
|---|---|
| File | Open, Show in Explorer, Copy path, Re-index now, Open settings folder, Exit |
| Edit | Find, Clear search, Cut, Copy, Paste, Select all |
| View | Details list, Thumbnails, Preview pane, thumbnail size, Theme, Full screen |
| Tools | Find duplicates, Largest files, Why isn't a file found, Pinned and recent files, Activity log, Pause live updates, File types, Settings, Setup wizard, Quick search bar |
| Help | Documentation, Report an issue, Check for updates (opens the releases page), Keyboard shortcuts, About |

| Shortcut | Action |
|---|---|
| Enter / Ctrl + Enter | Open / show in Explorer |
| Ctrl + Shift + C | Copy path |
| Esc | Clear the search |
| Ctrl + F | Focus the search box |
| Ctrl + scroll, Ctrl + / − / 0 | Resize thumbnails |
| Ctrl + P | Preview pane |
| F2 | Rename the chosen result (only with Settings, General, Rename and delete files on) |
| Ctrl + Delete | Move the chosen results to the Recycle Bin after a confirmation (same setting) |
| Shift + F10 or the Menu key | The Windows menu for the chosen results |
| Ctrl + D | Find duplicates |
| Ctrl + T | File types |
| Ctrl + , | Settings |
| Tab | Complete the filter being typed in the search box |
| Alt + Up / Alt + Down | Walk through recent searches (search box and quick bar) |
| Ctrl + Shift + R | Re-index now |

## Troubleshooting and FAQ

**Windows SmartScreen blocks the installer.** The release is not code-signed yet. Choose *More info*, then *Run anyway*, and compare the file with `SHA256SUMS.txt` on the release page.

**Buster asks for administrator rights every time.** Reading the file table needs them. Install the background service (Settings → General → Background service) to stop being asked, or switch on **Settings → General → Start with Windows** to start it at sign-in without a prompt.

**Nothing, or almost nothing, is indexed, or my large files are missing.** Open Settings → Indexing. A folder under *Never index these folders* (a whole user folder such as `C:\Users\you` holds your Videos, Downloads and Documents), the *Windows and program files* skip, or a chosen-folders list that does not include where the files are, hides everything inside. Remove the folder, press **Apply and re-index**, and Buster rebuilds the index. The status bar's "leaving out ..." link opens the same place, and the search box's "Why isn't a file found?" (Tools menu) names the rule that hides a given file.

**A file or drive is missing.** Open Settings → Drives and check the drive is ticked and, for USB or network drives, that removable or network drives are on. Then try File → Re-index now.

**Search results look out of date.** Buster updates live; if something seems wrong, use File → Re-index now. If Windows resets its change journal, Buster notices and re-indexes by itself (you will briefly see "Re-indexing").

**Thumbnails are icons instead of previews.** Previews come from Windows' own thumbnail handlers. Photos and videos work out of the box; PDFs need a PDF app that provides a thumbnail handler (Edge-only systems may show icons); Office files need Office, and only show a preview if the document stored one.

**Buster scanned again after I updated it, or after I changed the folder rules.** The saved index is only reused by the same Buster version and the same folder rules. After an update, or after you change the rules, Buster builds it once more (about 4 to 6 seconds per 1.4 million files on a fast SSD, longer on a hard disk) and saves it again. If the Windows change journal was reset while Buster was closed, or a disk was replaced, that drive is read again too.

**Can I make Buster forget its saved index?** Close Buster and delete `index.bin` (its location is shown in Settings → Data). The next start scans once and saves a new one. File → Re-index now does the same without closing.

**A file I created in a skipped folder is not found.** That is what skip rules do. Check Settings → Indexing, change the rule and press Apply and re-index.

**Does Buster upload anything?** No. It has no telemetry. The only network use is reading a network drive you chose to index, and the Help menu links, which open in your browser.

**The shortcut does nothing, or says another program uses it.** Only one program can own a global shortcut. Choose another one in Settings → General; Buster keeps the previous shortcut when a new one is refused.

**The quick search bar shows "still indexing".** It needs the index, just like the main window; right after the very first setup it is ready as soon as the scan finishes.

**A filter I typed does nothing.** Check the chip under the search box: a dashed chip means Buster could not read the value (it says why when you point at it). Words ending in a colon that are not a known filter are searched as plain text.

**Does Buster read my files?** Not for searching: names, sizes and dates come from the file system. Windows reads files to make thumbnails, and "Verify contents" in the duplicate finder reads the files you ask it to compare.

**Can the duplicate finder delete the wrong thing?** It only moves files to the Recycle Bin, never removes the last copy, never works from paths sent by the UI, and shows exactly what will move before you confirm. Everything can be restored from the Recycle Bin.

**Where do I report a problem?** Help → Report an issue, or [GitHub Issues](https://github.com/KaZuN00B/Buster/issues). Please do not paste private file names.

## Uninstalling

Use **Settings → Apps → Installed apps → Buster → Uninstall**. The uninstaller also removes the sign-in task and the background service. Three folders remain for a clean removal by hand: your settings in `%APPDATA%\Buster`, the saved index in `%LOCALAPPDATA%\Buster`, and the web view's cache in `%LOCALAPPDATA%\com.buster.app`. The portable version creates the web view cache folder as well, and keeps its settings and saved index next to the program. If you used the portable version with **Start with Windows**, switch the option off before deleting it, or run `schtasks /Delete /TN Buster /F` in an administrator terminal.
