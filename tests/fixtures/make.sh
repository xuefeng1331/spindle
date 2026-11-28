#!/usr/bin/env bash
# Regenerates the audio fixtures the tests use (44.1 kHz stereo). Needs ffmpeg with libmp3lame.
set -euo pipefail
cd "$(dirname "$0")"

ff() { ffmpeg -v error -y "$@"; }
# a 440 Hz sine at 0.5 amplitude on both channels, starting at time offset $1, lasting $2 seconds
sine() { echo "aevalsrc=0.5*sin(2*PI*440*(t+$1))|0.5*sin(2*PI*440*(t+$1)):s=44100:d=$2"; }

ff -f lavfi -i "$(sine 0 2)" -c:a libmp3lame -b:a 192k -metadata title="Sine A" -metadata artist="Test" sine440_2s.mp3

# one continuous 2 s sine split at exactly 1.000 s, each half encoded on its own (for the gapless join test)
ff -f lavfi -i "$(sine 0 1)" -c:a libmp3lame -b:a 192k part_a.mp3
ff -f lavfi -i "$(sine 1 1)" -c:a libmp3lame -b:a 192k part_b.mp3

# the first 60 % of the bytes: a file that ends mid-stream
size=$(stat -c %s sine440_2s.mp3)
head -c $((size * 60 / 100)) sine440_2s.mp3 > truncated.mp3

# sine440_2s with an embedded 64x64 solid red cover
tmp=$(mktemp --suffix=.jpg)
trap 'rm -f "$tmp"' EXIT
ff -f lavfi -i color=c=red:s=64x64 -frames:v 1 "$tmp"
ff -i sine440_2s.mp3 -i "$tmp" -map 0 -map 1 -c:a copy -c:v mjpeg -disposition:v attached_pic -id3v2_version 3 cover.mp3

# 0.5 s, no tags at all
ff -f lavfi -i "$(sine 0 0.5)" -c:a pcm_s16le -map_metadata -1 -fflags +bitexact tagless.wav

# one 0.5 s tone per supported format, tagged "Tone <ext>" / "Test" where the container holds tags
tone="aevalsrc=0.5*sin(2*PI*440*t)|0.5*sin(2*PI*440*t):s=48000:d=0.5"
fmt() { local out=$1; shift; ff -f lavfi -i "$tone" "$@" -metadata title="Tone ${out#tone.}" -metadata artist="Test" "$out"; }
fmt tone.mp3 -c:a libmp3lame -b:a 128k
fmt tone.mp2 -c:a mp2 -b:a 128k  # the raw MP2 muxer writes no tags
fmt tone.flac -c:a flac
fmt tone.ogg -c:a libvorbis
fmt tone.opus -c:a libopus -b:a 64k
fmt tone.m4a -c:a aac -b:a 128k
fmt tone.aac -c:a aac -b:a 128k -f adts -write_id3v2 1
fmt tone.wav -c:a pcm_s16le
fmt tone.aiff -c:a pcm_s16be -write_id3v2 1
fmt tone.caf -c:a alac
fmt tone.webm -c:a libopus -b:a 64k
fmt tone.mka -c:a flac

# an MP3 whose Info header says 0 frames, as some encoders leave it (the user's NST nonstop mixes)
cp sine440_2s.mp3 zero_count.mp3
off=$(grep -obUa Info zero_count.mp3 | head -1 | cut -d: -f1)
printf '\0\0\0\0' | dd of=zero_count.mp3 bs=1 seek=$((off + 8)) conv=notrunc status=none
# a WAV with a header and no samples
ff -f lavfi -i anullsrc=r=44100:cl=stereo -t 0 -c:a pcm_s16le empty.wav
# channel mapping: a mono sine, and 5.1 with a different constant per channel (FL 0.25, FR -0.5, FC 0.75, rest 0)
ff -f lavfi -i "aevalsrc=0.5*sin(2*PI*440*t):s=44100:d=0.5" -c:a pcm_s16le mono.wav
ff -f lavfi -i "aevalsrc=0.25|-0.5|0.75|0|0|0:s=44100:d=0.5:c=5.1" -c:a flac surround.flac
# a fragmented MP4 (as YouTube downloads are): the header's length is 0, so the tag reader reports none
ff -f lavfi -i "$(sine 0 1)" -c:a aac -f mp4 -movflags frag_keyframe+empty_moov fragmented.m4a
# a fragmented MP4 whose video track ends before its audio (also "WIMY - pages"): symphonia can't seek past the video
ff -f lavfi -i testsrc=s=32x32:d=0.3:r=10 -f lavfi -i "$(sine 0 1)" -map 0 -map 1 -c:v libx264 -c:a aac -f mp4 -movflags frag_keyframe+empty_moov short_video.m4a
