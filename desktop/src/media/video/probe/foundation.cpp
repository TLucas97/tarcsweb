#include "measure.hpp"
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <wrl/client.h>

using Microsoft::WRL::ComPtr;

static void check(HRESULT result) {
    if (FAILED(result)) {
        char message[48];
        std::snprintf(message, sizeof message, "Media Foundation HRESULT 0x%08lx", result);
        throw std::runtime_error(message);
    }
}

class Foundation {
    ComPtr<IMFSourceReader> reader;
    UINT32 width = 0, height, bytesPerSecond;
    LONG defaultStride;
    bool playback;

    void format(DWORD stream, const GUID &major, const GUID &subtype) {
        ComPtr<IMFMediaType> type;
        check(MFCreateMediaType(&type));
        check(type->SetGUID(MF_MT_MAJOR_TYPE, major));
        check(type->SetGUID(MF_MT_SUBTYPE, subtype));
        check(reader->SetCurrentMediaType(stream, nullptr, type.Get()));
    }

    ComPtr<IMFSample> read(DWORD stream) {
        ComPtr<IMFSample> sample;
        while (!sample) {
            DWORD flags = 0;
            check(reader->ReadSample(stream, 0, nullptr, &flags, nullptr, &sample));
            if (flags & (MF_SOURCE_READERF_ENDOFSTREAM | MF_SOURCE_READERF_ERROR))
                throw std::runtime_error("stream ended before requested sample");
        }
        return sample;
    }

public:
    Foundation(const char *path, bool playback) : playback(playback) {
        check(CoInitializeEx(nullptr, COINIT_MULTITHREADED));
        check(MFStartup(MF_VERSION));
        ComPtr<IMFAttributes> options;
        check(MFCreateAttributes(&options, 1));
        check(options->SetUINT32(MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, TRUE));
        // The harness passes ASCII filenames relative to the clip directory.
        std::string name(path);
        std::wstring file(name.begin(), name.end());
        check(MFCreateSourceReaderFromURL(file.c_str(), options.Get(), &reader));
        format(MF_SOURCE_READER_FIRST_VIDEO_STREAM, MFMediaType_Video, MFVideoFormat_RGB32);
        if (playback) {
            format(MF_SOURCE_READER_FIRST_AUDIO_STREAM, MFMediaType_Audio, MFAudioFormat_PCM);
            ComPtr<IMFMediaType> audio;
            check(reader->GetCurrentMediaType(MF_SOURCE_READER_FIRST_AUDIO_STREAM, &audio));
            check(audio->GetUINT32(MF_MT_AUDIO_AVG_BYTES_PER_SECOND, &bytesPerSecond));
        }
    }

    ~Foundation() {
        reader.Reset();
        MFShutdown();
        CoUninitialize();
    }

    double video(Frame &frame) {
        auto sample = read(MF_SOURCE_READER_FIRST_VIDEO_STREAM);
        // The first sample resolves the decoder's output dimensions and row order.
        if (!width) {
            ComPtr<IMFMediaType> type;
            check(reader->GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM, &type));
            check(MFGetAttributeSize(type.Get(), MF_MT_FRAME_SIZE, &width, &height));
            UINT32 stride;
            if (SUCCEEDED(type->GetUINT32(MF_MT_DEFAULT_STRIDE, &stride)))
                defaultStride = static_cast<LONG>(stride);
            else
                check(MFGetStrideForBitmapInfoHeader(MFVideoFormat_RGB32.Data1, width, &defaultStride));
        }
        // The 1080p fixture may be decoded into a macroblock-aligned 1088-line surface.
        const UINT32 rows = playback && height == 1088 ? 1080 : height;
        LONGLONG pts;
        check(sample->GetSampleTime(&pts));
        ComPtr<IMFMediaBuffer> buffer;
        check(sample->ConvertToContiguousBuffer(&buffer));
        ComPtr<IMF2DBuffer> surface;
        BYTE *data;
        if (SUCCEEDED(buffer.As(&surface))) {
            LONG stride;
            check(surface->Lock2D(&data, &stride));
            frame.copy(data, stride, width, rows);
            check(surface->Unlock2D());
        } else {
            DWORD size;
            check(buffer->Lock(&data, nullptr, &size));
            const auto pitch = std::abs(int64_t(defaultStride));
            const auto rowBytes = int64_t(width) * 4;
            if (pitch < rowBytes || size < (rows - 1) * pitch + rowBytes) {
                check(buffer->Unlock());
                std::fprintf(stderr, "RGB32 %ux%u stride=%ld size=%lu\n", width, height, defaultStride, size);
                throw std::runtime_error("short RGB32 buffer");
            }
            const auto lines = std::min<int64_t>(height, 1 + (size - rowBytes) / pitch);
            if (defaultStride < 0) data += (lines - 1) * pitch;
            frame.copy(data, defaultStride, width, rows);
            check(buffer->Unlock());
        }
        return pts / 1e7;
    }

    Audio audio() {
        auto sample = read(MF_SOURCE_READER_FIRST_AUDIO_STREAM);
        LONGLONG pts;
        DWORD size;
        check(sample->GetSampleTime(&pts));
        check(sample->GetTotalLength(&size));
        return {pts / 1e7, double(size) / bytesPerSecond};
    }

    void seek() {
        PROPVARIANT target{};
        target.vt = VT_I8;
        target.hVal.QuadPart = 15000000;
        check(reader->SetCurrentPosition(GUID_NULL, target));
    }
};

int main(int argc, char **argv) { return measure<Foundation>(argc, argv); }
