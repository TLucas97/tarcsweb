#include "measure.hpp"
#import <AVFoundation/AVFoundation.h>

class AVProbe {
    AVURLAsset *asset;
    AVAssetReader *reader;
    AVAssetReaderTrackOutput *images, *sound;

    AVAssetReaderTrackOutput *output(AVMediaType type, NSDictionary *settings) {
        AVAssetTrack *track = [asset tracksWithMediaType:type].firstObject;
        if (!track) throw std::runtime_error("missing track");
        auto out = [[AVAssetReaderTrackOutput alloc] initWithTrack:track outputSettings:settings];
        out.alwaysCopiesSampleData = NO;
        if (![reader canAddOutput:out]) throw std::runtime_error("unsupported track");
        [reader addOutput:out];
        return out;
    }

    void open(bool playback, CMTime start) {
        NSError *error = nil;
        reader = [[AVAssetReader alloc] initWithAsset:asset error:&error];
        if (!reader) throw std::runtime_error(error.localizedDescription.UTF8String);
        reader.timeRange = CMTimeRangeMake(start, kCMTimePositiveInfinity);
        images = output(AVMediaTypeVideo, @{
            (__bridge NSString *)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_32BGRA)
        });
        if (playback) sound = output(AVMediaTypeAudio, @{AVFormatIDKey: @(kAudioFormatLinearPCM)});
        if (![reader startReading]) throw std::runtime_error("reader failed to start");
    }

public:
    AVProbe(const char *path, bool playback) {
        auto url = [NSURL fileURLWithPath:[NSString stringWithUTF8String:path]];
        asset = [AVURLAsset URLAssetWithURL:url options:nil];
        open(playback, kCMTimeZero);
    }

    double video(Frame &frame) {
        @autoreleasepool {
            auto sample = [images copyNextSampleBuffer];
            if (!sample) throw std::runtime_error("no image");
            auto pixels = CMSampleBufferGetImageBuffer(sample);
            if (!pixels || CVPixelBufferLockBaseAddress(pixels, kCVPixelBufferLock_ReadOnly))
                throw std::runtime_error("cannot lock pixel buffer");
            frame.copy(static_cast<unsigned char *>(CVPixelBufferGetBaseAddress(pixels)),
                       CVPixelBufferGetBytesPerRow(pixels), CVPixelBufferGetWidth(pixels),
                       CVPixelBufferGetHeight(pixels));
            CVPixelBufferUnlockBaseAddress(pixels, kCVPixelBufferLock_ReadOnly);
            double pts = CMTimeGetSeconds(CMSampleBufferGetPresentationTimeStamp(sample));
            CFRelease(sample);
            return pts;
        }
    }

    Audio audio() {
        auto sample = [sound copyNextSampleBuffer];
        if (!sample) throw std::runtime_error("no audio");
        Audio pcm{CMTimeGetSeconds(CMSampleBufferGetPresentationTimeStamp(sample)),
                  CMSampleBufferGetNumSamples(sample) / 48000.};
        CFRelease(sample);
        return pcm;
    }

    void seek() {
        [reader cancelReading];
        open(false, CMTimeMake(3, 2));
    }
};

int main(int argc, char **argv) {
    @autoreleasepool {
        return measure<AVProbe>(argc, argv);
    }
}
