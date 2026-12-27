# Test fixtures

Synthetic sine tones, no third party material. `generate.sh` holds the exact
ffmpeg commands (bit-exact flags, no metadata); run `sh generate.sh` here.

| File                 | Rate  | Length | Content                              |
|----------------------|-------|--------|--------------------------------------|
| `mono.wav/.flac`     | 8000  | 1.5 s  | 440 Hz                               |
| `second.wav/.flac`   | 8000  | 1.0 s  | 700 Hz                               |
| `stereo.wav/.flac`   | 8000  | 1.0 s  | 500 Hz left, 1200 Hz right (quieter) |
| `rate11k.wav/.flac`  | 11025 | 1.0 s  | 600 Hz                               |
| `tone.mp3/.ogg/.m4a` | 44100 | 1.5 s  | 440 Hz                               |
| `tone.opus`          | 48000 | 1.5 s  | 440 Hz                               |

Each `.wav` and `.flac` pair holds the same 16 bit samples.
