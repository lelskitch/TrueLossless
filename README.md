# TrueLossless

<p align="center">
  <img src="assets/titlelogo.png" alt="Title Logo for TrueLossless" width="700">
</p>

<p align="center">
  <img src="assets/exampleui.png" alt="UI of the program, with an example of some imported media" width="665">
</p>

The FLAC you just downloaded, the WAV you just ripped... are they lossless? 
No, really, are they? A lot of artists incorrectly export their masters, and a lot of digital music gets uploaded or transferred in a lossy format, disguised as a high quality lossless file. Sure, music players show a big bitrate, but the quality the WAV originally had or the detail a lossy file threw away never comes back, however big it looks. 
TrueLossless ignores what the file claims and looks at the audio itself :)

- Point it at one file, a pile of files or a whole music folder (sub-folders included). You can even drag and drop some in.

- Each file gets a verdict with a confidence figure and the reason in plain words:
  - **Genuine**: nothing wrong found.
  - **Inflated**: no proof of anything lossy, but the file claims more than it holds (padded bits, upsampling, "hi-res" that isn't).
  - **Suspect**: may have been made from lossy audio.
  - **Fake**: made from lossy audio.
  - **Can't tell**: nothing to judge (silent, very short, or openly lossy such as an AAC `.m4a`).
  - **Error**: the file couldn't be read.

- It reports the bit depth actually in use, the sample rate the content actually needs, and what the audio appears to have been made from.

- Reads **WAV, FLAC, AIFF, CAF and ALAC** (`.m4a`).



## Quick Start

1. Build it (see [Building from source](#building-from-source)) and run **`TrueLossless.exe`**.
2. Drag your music folder onto the window. Or use **Add folder** / **Add files** (Ctrl or Shift click picks several at once). Openly lossy files (`.mp3`, `.ogg` and so on) in a folder are left alone, and the bottom bar says how many.
3. Click any row to see why it got its verdict, with a spectrogram so you can check by eye.
4. Optional: **Export CSV** saves the list. Tick files and press **Move ticked** to put them in another folder.

## What it can and can't tell

| What happened to the audio | What you will see |
|---|---|
| MP3 or AAC turned back into WAV/FLAC, up to 320 kbps | **Fake**, with the codec named (at 320 kbps now and then only **Suspect**) |
| Ogg Vorbis turned back into WAV/FLAC, up to quality 8 | **Fake**, with the codec named |
| Ogg Vorbis at its very top setting (quality 10) | **Suspect**, sometimes **Fake** |
| MP3 or AAC file simply renamed, or tucked inside a WAV wrapper | **Fake** |
| 16-bit audio padded out to 24 or 32 bit | **Inflated** |
| 44.1/48 kHz audio upsampled to 88.2 kHz or higher | usually **Inflated** (a sloppy upsample that smears far past the old limit can slip through) |
| Hi-res file (88.2 kHz and up) with an edge below 24 kHz and next to nothing above it | **Inflated** |
| MP3, AAC or Vorbis, then upsampled to hi-res | mostly **Fake**; at 320 kbps, or if trimmed after upsampling, it may only say **Inflated** |
| Opus turned back into WAV/FLAC (common from video sites) | usually **Suspect** only |
| MP3 up to 160 kbps or AAC 128, then resampled (44.1 to 48 kHz or back) | mostly **Fake**, judged on the cut-off alone |
| MP3 192 to 320 kbps or AAC 192, then resampled | usually **Suspect** only |
| 256 kbps AAC, then resampled | usually **missed** (says **Genuine**) |
| Other heavy processing after lossy compression | may only be **Suspect**, or slip through |
| Nothing wrong but a sharp cut-off between 15 and 18 kHz (old, lo-fi or filtered masters) | can wrongly say **Fake**, judged on the cut-off alone |
| Nothing wrong but a cut-off below 15 kHz or between 18 and 20.4 kHz (old or filtered masters) | **Suspect** at most (**Inflated** in hi-res files) |
| MQA encoded FLAC / WAV | **not recognised yet**, may well say **Genuine** |

A file that is cut off or corrupted is also marked **Damaged**. That is separate from the verdict.

These results come from several sets of test files: lossy copies I made from a sample of my own tracks, one track from each of about 1,500 albums in my library, every track of the roughly 250 albums that stood out, and 152 tracks from CDs I ripped myself. Of those 152, 146 came out **Genuine**, 5 **Suspect** and 1 **Fake** (that master itself stops at 16 kHz, which looks the same as a lossy cut-off). Old, lo-fi or heavily filtered recordings are the likeliest to be questioned, so check by eye before you throw anything away.

> **Note:** A shop-bought CD is not always clean either. Some are pressed from audio that had already been through lossy compression, so a good rip of a real disc can rightly come out **Fake**. The rip is not at fault, and ripping it again will not change the result.

A verdict is evidence, not proof. **Genuine** means "no sign of damage found", not "certified original". The original bitrate cannot be read back out of a WAV: the "quality similar to" figure is an estimate from what is missing.

## How it works

1. **Container check...** The first bytes show what the file really is, whatever its name.
2. **Bit depth...** If the lowest bits are never used, the audio has fewer bits than the header claims.
3. **Cut-off...** Lossy encoders chop off the highest frequencies with a near vertical wall. Real recordings often fade out gradually. The same test spots upsampling.
4. **Lossy fingerprint...** MP3, AAC and Vorbis work on fixed blocks of audio and round many small values to zero. Redoing their maths at the right alignment makes those zeros show up again. Genuine audio looks the same at every alignment. This is what catches high bitrate files that keep almost all the frequencies. Hi-res files are converted down to 44.1 and 48 kHz first, because the blocks only show at the encoder's own rate. It is shown as a score: higher means stronger evidence. The **Help** button in the app explains every number should you need a better understanding.

## How it interacts with your system

- **Reads:** only the files and folders you give it. Shortcuts and junctions inside folders are not followed.
- **Writes:** nothing on its own, only when you ask:
  - **Export CSV** saves the list as a CSV file wherever you choose.
  - **Move ticked** moves the files themselves, and adds `truelossless-moves.csv` to the destination folder listing what came from where. It is a history: **Undo move** does not remove lines from it.
- **Moving files:** always asks first, keeps your folder layout without overwriting (starting with the folder you added, so if you add `Music` and move `Music\Album A\song.flac`, it lands in `Destination\Music\Album A\song.flac`), and has an **Undo move** button for the last batch (while the app stays open). A file that another program is holding stays put. The window won't close until a move has actually finished.
- **Other programs:** starts Windows Explorer only when you ask it to show a file.
- **Network:** none. No telemetry, nothing sent or fetched. Entirely yours.
- **Registry, services, startup entries, settings files:** the app creates none. Windows' own file and folder pickers may remember the last folder used, as they do for any program.
- **Uninstall:** to do so, delete the built executable.

## Options

There are no settings to configure for this, however you can pass files or folders on the command line (or drop them onto the exe) to scan them at start up using:

```powershell
.\TrueLossless.exe "C:\path\to\music folder" "C:\path\to\song.filetype"
```

## Building from source

You need [Rust](https://rustup.rs) with the MSVC toolchain (tested with Rust 1.99) and the Microsoft C++ Build Tools (rustup offers to install them)

```powershell
.\build.ps1      # creates the program at dist\TrueLossless.exe
```

Or double click `build.bat`. The first build downloads the libraries from crates.io, after that no connection is needed. The script compiles gently (half your CPU threads, low priority); `.\build.ps1 -FullSpeed` removes the brakes.

## Compatibility

Tested and built on Windows 11.
The exe is self contained (no runtime to install). The window needs a graphics driver that does Direct3D 12, Vulkan or OpenGL. Windows 10 should work but has not been checked. 



The application skips TTA, TAK, OptimFROG, Shorten, Wave64, RF64, DSD, WavPack, and Monkey's Audio, as they are not currently supported. 

MQA files open as normal, however the MQA part isn't detected, so they may come out **Genuine**.




## Licence

MIT, see [LICENSE](LICENSE). Libraries used and their licences are listed in [THIRD_PARTY.md](THIRD_PARTY.md).
