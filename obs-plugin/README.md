# Holy Crop OBS source plugin (optional)

An OBS input source, **"Holy Crop Live (shared memory)"**, that shows the reframed 9:16 output
by reading the shared-memory frame ring Holy Crop publishes. You only need it if Syphon
(macOS), Spout2 (Windows), v4l2loopback (Linux) or the local SRT stream don't suit you; those
work with a stock OBS install.

## Build

You need CMake ≥ 3.28, a C++17 compiler and an OBS Studio development tree (or SDK) that
provides `libobsConfig.cmake`:

```bash
cmake -S obs-plugin -B build/obs-plugin -DCMAKE_PREFIX_PATH=/path/to/obs-studio/build
cmake --build build/obs-plugin --config Release
cmake --install build/obs-plugin --prefix ~/.config/obs-studio/plugins/holycrop-source   # Linux example
```

On macOS, copy the built `holycrop-source.plugin` to
`~/Library/Application Support/obs-studio/plugins/`; on Windows, copy `holycrop-source.dll`
and the `data` folder into `%ProgramFiles%\obs-studio\obs-plugins\64bit` / `data\obs-plugins`.

## Use

1. In Holy Crop, enable the **OBS Plugin (shared memory)** output (CLI: `holycrop-cli run … --shm`).
2. In OBS, add **Holy Crop Live (shared memory)** to a scene. The segment name defaults to
   `holycrop-live` and only needs changing when you run several Holy Crop instances.

`Connect to OBS → Add Holy Crop Source` in the app creates the source for you when the plugin
is installed.

## Protocol

`include/holycrop_shm.h` documents the segment layout and the per-slot sequence-lock read
protocol. `tests/shm_reader_probe.cpp` is a stand-alone reader for checking a running
Holy Crop without OBS:

```bash
c++ -std=c++17 -Iobs-plugin/include obs-plugin/src/shm-reader.cpp obs-plugin/tests/shm_reader_probe.cpp -o shm_probe
./shm_probe holycrop-live 30
```
