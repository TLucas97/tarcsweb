#include "measure.hpp"
#include <gst/app/gstappsink.h>
#include <memory>

class GStreamer {
    GstElement *player, *images, *sound;

    static GstElement *sink(const char *format, guint limit) {
        auto element = gst_element_factory_make("appsink", nullptr);
        if (!element) throw std::runtime_error("missing appsink");
        auto caps = gst_caps_from_string(format);
        g_object_set(element, "caps", caps, "sync", FALSE, "max-buffers", limit,
                     "wait-on-eos", FALSE, nullptr);
        gst_caps_unref(caps);
        return element;
    }

    static auto pull(GstElement *sink) {
        auto sample = gst_app_sink_try_pull_sample(GST_APP_SINK(sink), 8 * GST_SECOND);
        if (!sample) throw std::runtime_error("missing decoded sample");
        return std::unique_ptr<GstSample, decltype(&gst_sample_unref)>(sample, gst_sample_unref);
    }

    static double pts(GstSample *sample) {
        // MP4 edit lists can shift raw timestamps by several frames.
        auto time = GST_BUFFER_PTS(gst_sample_get_buffer(sample));
        return gst_segment_to_stream_time(gst_sample_get_segment(sample), GST_FORMAT_TIME, time) / 1e9;
    }

public:
    GStreamer(const char *path, bool playback) {
        gst_init(nullptr, nullptr);
        player = gst_element_factory_make("playbin", nullptr);
        if (!player) throw std::runtime_error("missing playbin");
        images = sink("video/x-raw,format=BGRA", 2);
        sound = sink("audio/x-raw,format=S16LE,rate=48000,channels=1", 0);
        auto uri = gst_filename_to_uri(path, nullptr);
        g_object_set(player, "uri", uri, "video-sink", images, "audio-sink", sound, nullptr);
        g_free(uri);
        if (!playback) gst_util_set_object_arg(G_OBJECT(player), "flags", "video");
        if (gst_element_set_state(player, GST_STATE_PLAYING) == GST_STATE_CHANGE_FAILURE)
            throw std::runtime_error("could not start playback");
    }

    ~GStreamer() {
        gst_element_set_state(player, GST_STATE_NULL);
        gst_object_unref(player);
        std::ofstream licenses("plugins.tsv");
        auto plugins = gst_registry_get_plugin_list(gst_registry_get());
        for (auto item = plugins; item; item = item->next) {
            auto plugin = GST_PLUGIN(item->data);
            licenses << gst_plugin_get_name(plugin) << '\t' << gst_plugin_get_license(plugin) << '\n';
        }
        gst_plugin_list_free(plugins);
    }

    double video(Frame &frame) {
        auto sample = pull(images);
        auto buffer = gst_sample_get_buffer(sample.get());
        GstMapInfo info{};
        if (!gst_buffer_map(buffer, &info, GST_MAP_READ)) throw std::runtime_error("cannot map BGRA");
        frame.bgra.assign(info.data, info.data + info.size);
        gst_buffer_unmap(buffer, &info);
        return pts(sample.get());
    }

    Audio audio() {
        auto sample = pull(sound);
        auto buffer = gst_sample_get_buffer(sample.get());
        return {pts(sample.get()), gst_buffer_get_size(buffer) / 96000.};
    }

    void seek() {
        auto flags = GstSeekFlags(GST_SEEK_FLAG_FLUSH | GST_SEEK_FLAG_ACCURATE);
        if (!gst_element_seek_simple(player, GST_FORMAT_TIME, flags, 1500 * GST_MSECOND))
            throw std::runtime_error("seek failed");
    }
};

int main(int argc, char **argv) { return measure<GStreamer>(argc, argv); }
