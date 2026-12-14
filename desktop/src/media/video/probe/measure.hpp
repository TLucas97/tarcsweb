#pragma once

#include <algorithm>
#include <chrono>
#include <cmath>
#include <cstdio>
#include <cstdint>
#include <deque>
#include <fstream>
#include <stdexcept>
#include <string>
#include <thread>
#include <vector>
#ifdef _WIN32
#define NOMINMAX
#include <windows.h>
#else
#include <sys/resource.h>
#endif

using Clock = std::chrono::steady_clock;
using Seconds = std::chrono::duration<double>;

static double cpu_seconds() {
#ifdef _WIN32
    FILETIME start, end, kernel, user;
    if (!GetProcessTimes(GetCurrentProcess(), &start, &end, &kernel, &user))
        throw std::runtime_error("GetProcessTimes failed");
    auto ticks = [](FILETIME t) { return (uint64_t(t.dwHighDateTime) << 32) | t.dwLowDateTime; };
    return (ticks(kernel) + ticks(user)) / 1e7;
#else
    rusage r{};
    if (getrusage(RUSAGE_SELF, &r)) throw std::runtime_error("getrusage failed");
    return r.ru_stime.tv_sec + r.ru_utime.tv_sec + (r.ru_stime.tv_usec + r.ru_utime.tv_usec) / 1e6;
#endif
}

struct Audio {
    double pts, duration;
};

struct Frame {
    std::vector<unsigned char> bgra;

    void copy(const unsigned char *row, int stride, int width, int height) {
        bgra.resize(width * height * 4);
        for (int y = 0; y < height; ++y)
            std::copy_n(row + y * stride, width * 4, bgra.data() + y * width * 4);
    }
};

template<class Decoder>
int measure(int argc, char **argv) {
    if (argc != 3) return 2;
    try {
        bool playback = std::string(argv[2]) == "play";
        Decoder decoder(argv[1], playback);
        Frame frame;
        double pts = decoder.video(frame);
        std::puts("frame");
        std::fflush(stdout);
        if (!playback) return 0;
        if (frame.bgra.size() != 1920 * 1080 * 4) throw std::runtime_error("unexpected frame size");
        std::ofstream("frame.bgra", std::ios::binary)
            .write(reinterpret_cast<const char *>(frame.bgra.data()), frame.bgra.size());

        // Simulate a 48 kHz output device on runners without audio hardware.
        struct Block { Audio pcm; double at; };
        std::deque<Block> output{{decoder.audio(), 0}};
        double queued = output.front().pcm.duration;
        auto start = Clock::now();
        auto cpu = cpu_seconds();
        std::vector<double> skew;
        int underruns = 0;
        for (int i = 0; i < 72; ++i) {
            if (i) pts = decoder.video(frame);
            while (queued < pts + 0.1) {
                auto pcm = decoder.audio();
                if (!(pcm.duration > 0)) throw std::runtime_error("empty PCM");
                double ready = Seconds(Clock::now() - start).count();
                if (ready > queued) {
                    ++underruns;
                    queued = ready;
                }
                output.push_back({pcm, queued});
                queued += pcm.duration;
            }
            std::this_thread::sleep_until(start + Seconds(pts));
            double now = Seconds(Clock::now() - start).count();
            while (output.size() > 1 && output[1].at <= now) output.pop_front();
            const auto &block = output.front();
            double audio_pts = block.pcm.pts + std::min(now - block.at, block.pcm.duration);
            skew.push_back(std::abs(audio_pts - pts) * 1000);
        }
        double wall = Seconds(Clock::now() - start).count();
        double percent = (cpu_seconds() - cpu) * 100 / wall;
        std::sort(skew.begin(), skew.end());
        std::printf("{\"frames\":72,\"wall_s\":%.4f,\"cpu_pct\":%.2f,"
                    "\"pcm_skew_p95_ms\":%.3f,\"late_audio_blocks\":%d}\n",
                    wall, percent, skew[68], underruns);
        std::fflush(stdout);

        auto seek = Clock::now();
        decoder.seek();
        do { pts = decoder.video(frame); } while (pts < 1.499);
        if (pts > 1.55) throw std::runtime_error("inaccurate seek");
        std::printf("{\"seek_ms\":%.3f,\"seek_pts_s\":%.4f}\n",
                    Seconds(Clock::now() - seek).count() * 1000, pts);
        return 0;
    } catch (const std::exception &e) {
        std::fprintf(stderr, "%s\n", e.what());
        return 1;
    }
}
