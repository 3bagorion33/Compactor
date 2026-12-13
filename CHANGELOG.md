# Changelog

## [0.11.4] - 2026-12-13

### Added

- Folder scanning is multithreaded (same thread setting as compression)
- The last chosen folder is remembered and opened at start, ready for
  Analyse; the folder dialog also starts there
- History page: every Compress run is recorded with the files it compressed,
  and can be rolled back (those files are decompressed again)

### Changed

- Incompressible entries without a recorded reason are labelled
  "not recorded" instead of "older version"

## [0.11.3] - 2026-12-13

### Added

- Logs page: errors and warnings grouped by cause with counts (click a cause
  to list its files), level filter, search, "Open log file". The log is also
  written to `compactor.log` next to the incompressible list. The tab shows
  the number of errors.
- Scan problems (unreadable folders, files whose size can't be read) are
  logged instead of being silently ignored

### Changed

- The single "excluded" line is replaced by one line per reason, each with
  its own colour in the bar: patterns, empty or outside size limits,
  online-only, system/read-only/temporary/LZNT1, incompressible by estimate,
  incompressible because Windows says compression is not beneficial, no size
  reduction after compression, incompressible from older versions (reason
  unknown), errors
- The incompressible list remembers why each file is on it; the Exclusions
  page shows the reason and you can search by it
- Taller main window so that every line fits

## [0.11.2] - 2026-12-13

### Added

- Settings checkboxes: compress read-only files (the attribute is restored
  afterwards), compress system files, compress temporary files, and repack
  old NTFS (LZNT1) compression into WOF compression
- Decompress also removes old NTFS (LZNT1) compression
- OneDrive and other cloud files that are online-only are never opened, so
  they are not downloaded; files that are on the disk are compressed as usual

### Changed

- Exclusion breakdown shows empty files, system, read-only, temporary and
  LZNT1 files separately

## [0.11.1] - 2026-12-13

### Fixed

- Incompressible files remembered by older versions (hashed
  `incompressible.dat`) did not appear on the Exclusions page. They are now
  moved into the readable list as soon as their folder is scanned, and
  removing them there really makes them compressible again.

### Changed

- The main window shows why files are excluded: patterns, size,
  system/read-only/temporary attributes, incompressible list, errors
- About page and crash reports point to github.com/3bagorion33/Compactor;
  Andrey (3bagorion33) added as co-author

## [0.11.0] - 2026-12-13

### Added

- Multithreaded compression and decompression, with a configurable thread
  count (0 = one per logical CPU)
- Setting for the estimated compression ratio above which files are skipped
  as incompressible (was hard-coded at 0.95; 1.00 disables the estimate)
- Settings for minimum and maximum file size, and optional "only compress
  files matching" patterns
- Exclusions page for the remembered incompressible files: search as you
  type, remove selected, remove all found, remove non-existent, clear all
- GitHub Actions build on windows-latest

### Changed

- Incompressible files are now stored as plain paths (`incompressible.txt`)
  so they can be listed; the old hashed `incompressible.dat` is still honoured
  and is removed by "Clear all"

## [0.10.1] - 2020-12-22

### Fixed

- Avoid high CPU usage in GUI loop ([#42])

## [0.10.0] - 2020-12-19

### Changed

- Update dependencies
- Minor UI tweaks due to changes in DPI handling
- Migrate to new dialog crates
- More small internal improvements by @Dr-Emann, thanks! ([#30], [#32])

### Fixed

- Exclusively lock files prior to compaction (should fix [#40], thanks @A-H-M)

## [0.9.0] - 2020-03-03

### Added

- Preserve file timestamps following compression/decompression ([#16])

## [0.8.0] - 2020-02-29

### Added

- Excluded directories now get skipped entirely ([#8])

### Changed

- Paused jobs no longer poll ([#10], @Dr-Emann)
- Less refcounting ([#9], @Dr-Emann)

### Fixed

- Tests ([#11], @Dr-Emann)

### Removed

- WofUtil.dll version check ([#6])

## [0.7.1] - 2019-07-17

### Added

- Initial release

[0.7.1]: https://github.com/Freaky/Compactor/releases/tag/v0.7.1
[0.8.0]: https://github.com/Freaky/Compactor/releases/tag/v0.8.0
[0.9.0]: https://github.com/Freaky/Compactor/releases/tag/v0.9.0
[0.10.0]: https://github.com/Freaky/Compactor/releases/tag/v0.10.0
[0.10.1]: https://github.com/Freaky/Compactor/releases/tag/v0.10.1
[#6]: https://github.com/Freaky/Compactor/issues/6
[#8]: https://github.com/Freaky/Compactor/issues/8
[#9]: https://github.com/Freaky/Compactor/pull/9
[#10]: https://github.com/Freaky/Compactor/pull/10
[#11]: https://github.com/Freaky/Compactor/pull/11
[#16]: https://github.com/Freaky/Compactor/issues/16
[#30]: https://github.com/Freaky/Compactor/pull/30
[#32]: https://github.com/Freaky/Compactor/pull/32
[#40]: https://github.com/Freaky/Compactor/issues/40
[#42]: https://github.com/Freaky/Compactor/issues/42