# Buster user guide

Buster finds files and folders on your computer instantly and helps you clean up duplicates. This guide covers everything in the app. For installation and a feature overview, see the [README](../README.md).

## Contents

1. [Getting started](#getting-started)
2. [The main window](#the-main-window)
3. [Searching](#searching)
4. [Filtering by type, size and date](#filtering-by-type-size-and-date)
5. [Views, thumbnails and the preview pane](#views-thumbnails-and-the-preview-pane)
6. [Working with results](#working-with-results)
7. [File types](#file-types)
8. [Finding duplicates](#finding-duplicates)
9. [Largest files](#largest-files)
10. [Drives](#drives)
11. [Settings](#settings)
12. [Menus and shortcuts](#menus-and-shortcuts)
13. [Troubleshooting and FAQ](#troubleshooting-and-faq)
14. [Uninstalling](#uninstalling)

## Getting started

1. Install Buster from the [latest release](https://github.com/KaZuN00B/Buster/releases/latest) (or run the portable `Buster-portable-x64.exe`). The files are not code-signed yet, so Windows SmartScreen shows a warning: choose **More info**, then **Run anyway**. Compare the download with `SHA256SUMS.txt` from the release page if you want to be sure it is intact.
2. Start Buster. Reading the NTFS master file table needs administrator rights. If Buster was started normally you see a screen with a **Restart as administrator** button; accept the Windows prompt.
3. The first start shows **Building your index** with a progress bar. On a typical SSD this takes a few seconds per million files. When it finishes Buster lists every file and folder on your drives, in name order.

Buster does this again on every start (about 4 to 6 seconds for 1.4 million files). Afterwards it keeps itself current: new, renamed and deleted files appear within a fraction of a second, with no need to refresh.

## The main window

| Area | What it does |
|---|---|
| Search box (top) | Type to search. Results update on every keystroke. |
| Header buttons | Find duplicates and Settings. |
| Toolbar | **Type** dropdown, active filter tags, **size** and **date** filters, **sort** menu, view buttons, thumbnail size slider, preview pane toggle. |
| Results | The list or thumbnail grid. Only the rows you can see are drawn, so millions of results stay smooth. |
| Preview pane (optional, right) | A large preview and details of the selected file, with Open, Show in folder and Copy path. |
| Status bar (bottom) | How many files are indexed and on which drives, how many results match, how long the search took, and how long a keystroke took to appear on screen. |

## Searching

- Type part of a name. Matching ignores upper and lower case and finds the text anywhere in the name.
- **Several words** must all be in the name: `report 2025 pdf`.
- **A word with a backslash** is matched against the whole path: `users\ .png` finds PNG files somewhere under a `users` folder; `projects\buster\ readme` finds files named readme inside `projects\buster`.
- An empty search shows everything.
- **Esc** clears the search and returns to the full list.

## Filtering by type, size and date

All filters combine with each other and with your search text.

- **Type** dropdown: tick any of Folders, Photos, Videos, Audio, PDF, Word, Excel, PowerPoint, Text and code, Archives, Apps, and your own types. Selected filters appear as tags beside the button; click a tag to remove it. **All files** or **Clear** resets the type filter. **Browse all file types…** opens the [file type catalog](#file-types).
- **Size**: any size, over 1 MB, 10 MB, 100 MB or 1 GB, or under 100 KB. Folders are never matched by a size filter.
- **Date** (last modified): any date, today, last 7 days, last 30 days, last year, or older than a year.
- **Sort**: Default (name order for the full list, index order for text searches), Name, Path, Size or Modified, ascending or descending. Clicking a column header in the details list does the same. Sorting by size or date covers the whole index, so "Size, descending" really shows your largest files first.

## Views, thumbnails and the preview pane

- **Details** shows a table with name, path, size and modified date. Choose which columns appear in Settings.
- **Thumbnails** shows a grid of previews. Photos, videos and PDFs show their content; other files show their type icon. Word and Excel files show a content preview when Microsoft Office's thumbnail handler is installed and the file contains one.
- **Resize like Explorer:** hold **Ctrl** and scroll the mouse wheel (or pinch on a trackpad) over the results. Thumbnails grow and shrink from 16 to 320 px; below 40 px the view switches to the details list. **Ctrl +**, **Ctrl −** and **Ctrl 0** do the same from the keyboard, and there is a slider in the toolbar.
- **Preview pane** (Ctrl + P): a large preview of the selected item, its full path, size and date.

## Working with results

| Action | How |
|---|---|
| Select | Click a row or tile, or use the arrow keys while the search box is focused |
| Open | Double-click, or press Enter |
| Show in Explorer | Ctrl + Enter, or the folder button on the row |
| Copy path | Ctrl + Shift + C, or the copy button on the row |

Buster never changes files from the results list. The only feature that removes files is the duplicate finder, described below.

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

## Drives

- **Fixed NTFS drives** are read from the file table, which is why indexing is so fast.
- **Every other drive** (exFAT, FAT32, ReFS, USB sticks, SD cards) is walked folder by folder, then watched for changes. Walking is slower than reading the file table: about 100,000 items per second on a fast SSD, less on slow media.
- **Plug and unplug:** a drive you plug in is indexed within a few seconds; a drive you remove disappears from the results just as quickly.
- **Network drives** (mapped drives such as `Z:`) are **off by default** because indexing over a network can be slow. Turn them on in **Settings → Drives**. If the connection drops, the drive's files are removed from the index and come back when it reconnects.

**Settings → Drives** shows every drive with its state and file count. Untick a drive to leave it out of the index.

## Settings

Open **Tools → Settings** (Ctrl + ,). Changes apply immediately.

| Tab | What you can change |
|---|---|
| Appearance | Theme (system, light, dark), accent color, row density |
| View | Default view and thumbnail size, preview pane, visible columns, default sort |
| File types | Hide built-in filters; create, edit and delete your own types |
| Drives | Which drives are indexed; removable and network drives |
| Data | Where the settings file is, open its folder, re-index now, reset to defaults |

Settings are saved as plain JSON in `%APPDATA%\Buster\settings.json`. To keep them next to the program instead (for a USB stick install), create an empty file named `portable.flag` next to `Buster.exe`. You can edit or back up the file; invalid values are replaced by defaults when it is read, and a corrupt file is kept as `settings.json.bad`.

## Menus and shortcuts

| Menu | Items |
|---|---|
| File | Open, Show in Explorer, Copy path, Re-index now, Open settings folder, Exit |
| Edit | Find, Clear search, Cut, Copy, Paste, Select all |
| View | Details list, Thumbnails, Preview pane, thumbnail size, Theme, Full screen |
| Tools | Find duplicates, Largest files, File types, Settings |
| Help | Documentation, Report an issue, Check for updates (opens the releases page), Keyboard shortcuts, About |

| Shortcut | Action |
|---|---|
| Enter / Ctrl + Enter | Open / show in Explorer |
| Ctrl + Shift + C | Copy path |
| Esc | Clear the search |
| Ctrl + F | Focus the search box |
| Ctrl + scroll, Ctrl + / − / 0 | Resize thumbnails |
| Ctrl + P | Preview pane |
| Ctrl + D | Find duplicates |
| Ctrl + T | File types |
| Ctrl + , | Settings |
| Ctrl + Shift + R | Re-index now |

## Troubleshooting and FAQ

**Windows SmartScreen blocks the installer.** The release is not code-signed yet. Choose *More info*, then *Run anyway*, and compare the file with `SHA256SUMS.txt` on the release page.

**Buster asks for administrator rights every time.** Reading the file table needs them. A background service that removes the prompt is planned (see the [roadmap](ROADMAP.md)).

**A file or drive is missing.** Open Settings → Drives and check the drive is ticked and, for USB or network drives, that removable or network drives are on. Then try File → Re-index now.

**Search results look out of date.** Buster updates live; if something seems wrong, use File → Re-index now. If Windows resets its change journal, Buster notices and re-indexes by itself (you will briefly see "Re-indexing").

**Thumbnails are icons instead of previews.** Previews come from Windows' own thumbnail handlers. Photos and videos work out of the box; PDFs need a PDF app that provides a thumbnail handler (Edge-only systems may show icons); Office files need Office, and only show a preview if the document stored one.

**The first start is slow.** Buster builds its index on every start, about 4 to 6 seconds per 1.4 million files on a fast SSD, longer on a hard disk. A saved index is on the roadmap.

**Does Buster upload anything?** No. It has no telemetry. The only network use is reading a network drive you chose to index, and the Help menu links, which open in your browser.

**Does Buster read my files?** Not for searching: names, sizes and dates come from the file system. Windows reads files to make thumbnails, and "Verify contents" in the duplicate finder reads the files you ask it to compare.

**Can the duplicate finder delete the wrong thing?** It only moves files to the Recycle Bin, never removes the last copy, never works from paths sent by the UI, and shows exactly what will move before you confirm. Everything can be restored from the Recycle Bin.

**Where do I report a problem?** Help → Report an issue, or [GitHub Issues](https://github.com/KaZuN00B/Buster/issues). Please do not paste private file names.

## Uninstalling

Use **Settings → Apps → Installed apps → Buster → Uninstall**. Two folders remain for a clean removal by hand: your settings in `%APPDATA%\Buster` and the web view's cache in `%LOCALAPPDATA%\com.buster.app`. The portable version creates the same web view cache folder.
