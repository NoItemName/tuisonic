#!/bin/sh
# Regenerates the synthetic fixtures. Run from this folder.
set -e
gen() { # expression, rate, seconds, output, codec options...
    expr=$1 rate=$2 secs=$3 out=$4
    shift 4
    ffmpeg -v error -y -f lavfi -i "aevalsrc=$expr:s=$rate:d=$secs" \
        -fflags +bitexact -flags:a +bitexact -map_metadata -1 "$@" "$out"
}
for ext in wav flac; do
    case $ext in wav) c=pcm_s16le ;; flac) c='flac -sample_fmt s16' ;; esac
    gen '0.5*sin(2*PI*440*t)' 8000 1.5 mono.$ext -c:a $c
    gen '0.5*sin(2*PI*700*t)' 8000 1.0 second.$ext -c:a $c
    gen '0.5*sin(2*PI*500*t)|0.3*sin(2*PI*1200*t)' 8000 1.0 stereo.$ext -c:a $c
    gen '0.5*sin(2*PI*600*t)' 11025 1.0 rate11k.$ext -c:a $c
done
gen '0.5*sin(2*PI*440*t)' 44100 1.5 tone.mp3 -c:a libmp3lame -b:a 64k
gen '0.5*sin(2*PI*440*t)' 44100 1.5 tone.ogg -c:a libvorbis -q:a 3
gen '0.5*sin(2*PI*440*t)' 48000 1.5 tone.opus -c:a libopus -b:a 64k
gen '0.5*sin(2*PI*440*t)' 44100 1.5 tone.m4a -c:a aac -b:a 64k
# A new frequency each second (300, 500, 700 and 900 Hz), and the same from
# the third second on, as a server answers a `stream` with an offset of 2 s.
for from in 0 2; do
    expr="0.5*sin(2*PI*(300+200*floor(t+$from))*(t+$from))"
    name=steps
    [ $from = 0 ] || name=steps_$from
    gen "$expr" 48000 $((4 - from)) $name.opus -c:a libopus -b:a 32k
    gen "$expr" 44100 $((4 - from)) $name.ogg -c:a libvorbis -q:a 1
    gen "$expr" 44100 $((4 - from)) $name.mp3 -c:a libmp3lame -b:a 32k
done
# `second` with ReplayGain tags, and Opus with its own R128 ones.
for ext in flac mp3 opus; do
    case $ext in
    flac) set -- -c:a flac -sample_fmt s16 -metadata REPLAYGAIN_TRACK_GAIN='-12.04 dB' \
        -metadata REPLAYGAIN_TRACK_PEAK=0.5 -metadata REPLAYGAIN_ALBUM_GAIN='-6.02 dB' \
        -metadata REPLAYGAIN_ALBUM_PEAK=0.5 ;;
    mp3) set -- -c:a libmp3lame -b:a 32k -id3v2_version 3 -metadata REPLAYGAIN_TRACK_GAIN='-12.04 dB' ;;
    opus) set -- -c:a libopus -b:a 32k -metadata R128_TRACK_GAIN=-4362 ;;
    esac
    ffmpeg -v error -y -f lavfi -i "aevalsrc=0.5*sin(2*PI*700*t):s=8000:d=1" \
        -fflags +bitexact -flags:a +bitexact -map_metadata -1 "$@" tagged.$ext
done
