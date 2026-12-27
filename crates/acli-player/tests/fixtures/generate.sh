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
