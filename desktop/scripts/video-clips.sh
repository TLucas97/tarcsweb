#!/usr/bin/env bash
set -euo pipefail

ffmpeg -loglevel error -y -f lavfi -i testsrc2=size=1920x1080:rate=24 \
    -f lavfi -i sine=frequency=880:sample_rate=48000 -t 4 \
    -c:v libx264 -threads 2 -preset veryfast -g 48 -c:a aac -movflags +faststart h264.mp4
encoders=$(ffmpeg -hide_banner -encoders)
for codec in hevc vp9 av1; do
    case $codec in
        hevc) encoder=(-c:v libx265 -preset ultrafast -tag:v hvc1 -x265-params pools=2:log-level=error) ;;
        vp9) encoder=(-c:v libvpx-vp9 -deadline realtime -cpu-used 6) ;;
        av1)
            case "$encoders" in
                *" libaom-av1 "*) encoder=(-c:v libaom-av1 -cpu-used 8) ;;
                *" libsvtav1 "*) encoder=(-c:v libsvtav1 -preset 10) ;;
                *" librav1e "*) encoder=(-c:v librav1e -speed 10) ;;
                *) echo "no encoder" > av1.skip; continue ;;
            esac ;;
    esac
    if ! ffmpeg -loglevel error -y -f lavfi -i testsrc2=size=320x180:rate=24 -t 0.5 \
        "${encoder[@]}" -threads 2 "$codec.tmp.mp4"; then
        echo "$codec skipped: encoding failed"
        continue
    fi
    mv "$codec.tmp.mp4" "$codec.mp4"
    if [[ $codec != hevc ]]; then
        if ffmpeg -loglevel error -y -i "$codec.mp4" -c copy "$codec.tmp.webm"; then
            mv "$codec.tmp.webm" "$codec.webm"
        fi
    fi
done
