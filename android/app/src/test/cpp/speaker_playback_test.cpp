#include "../../main/cpp/speaker_playback.h"
#include <cassert>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <vector>

static void encodePcm16Le(const std::vector<int16_t>& pcm, std::vector<uint8_t>& out) {
    out.resize(pcm.size() * 2);
    for (size_t i = 0; i < pcm.size(); ++i) {
        const auto v = static_cast<uint16_t>(pcm[i]);
        out[2 * i] = static_cast<uint8_t>(v & 0xFF);
        out[2 * i + 1] = static_cast<uint8_t>(v >> 8);
    }
}

static int maxStepDiff(const int16_t* stereo, int frames) {
    int maxDiff = 0;
    for (int i = 1; i < frames; ++i) {
        for (int ch = 0; ch < 2; ++ch) {
            const int d = std::abs(int(stereo[i * 2 + ch]) - int(stereo[(i - 1) * 2 + ch]));
            if (d > maxDiff) maxDiff = d;
        }
    }
    return maxDiff;
}

int main() {
    // 1) Initial wait is NOT counted as starvation.
    {
        SpeakerPlaybackPipeline p;
        int16_t out[192 * 2]{};
        for (int i = 0; i < 5; ++i) {
            const int peak = p.renderOutput(out, 192, 1.f);
            assert(peak == 0);
        }
        const auto s = p.starvationStats();
        assert(s.events == 0 && s.callbacks == 0 && s.zeroFrames == 0);
    }

    // 2) Unbroken PCM passes through untouched at gain == 1.0f.
    {
        SpeakerPlaybackPipeline p;
        int16_t in[240 * 2];
        for (int i = 0; i < 240; ++i) {
            in[i * 2] = static_cast<int16_t>(12000);
            in[i * 2 + 1] = static_cast<int16_t>(-12000);
        }
        assert(p.queueFrame(in, 240));
        assert(p.queueFrame(in, 240));
        int16_t out[192 * 2]{};
        const int peak = p.renderOutput(out, 192, 1.f);
        assert(peak == 12000);
        for (int i = 0; i < 192; ++i) {
            assert(out[i * 2] == 12000);
            assert(out[i * 2 + 1] == -12000);
        }
        assert(p.starvationStats().events == 0);
    }

    // 3) Mute preserves strictly zero output even across starvation/resume.
    {
        SpeakerPlaybackPipeline p;
        int16_t in[240 * 2];
        for (int i = 0; i < 240 * 2; ++i) in[i] = 15000;
        assert(p.queueFrame(in, 240));
        int16_t out[192 * 2]{};
        assert(p.renderOutput(out, 192, 0.f) == 0);
        for (int16_t v : out) assert(v == 0);
        // Starve while muted: output remains zero, starvation is still tracked.
        assert(p.renderOutput(out, 192, 0.f) == 0);
        for (int16_t v : out) assert(v == 0);
        assert(p.starvationStats().events == 1);
        assert(p.starvationStats().zeroFrames == 144);
    }

    // 4) Starvation ramp-out (partial and full) and resume ramp-in avoid step clicks.
    {
        SpeakerPlaybackPipeline p;
        int16_t dc[240 * 2];
        for (int i = 0; i < 240; ++i) {
            dc[i * 2] = 16000;
            dc[i * 2 + 1] = -16000;
        }
        assert(p.queueFrame(dc, 240));
        int16_t cb1[192 * 2]{};
        assert(p.renderOutput(cb1, 192, 1.f) == 16000);
        assert(p.queuedFrames() == 48);

        // Partial starvation: 48 frames available, 144 missing -> ramps smoothly down to 0.
        int16_t cb2[192 * 2]{};
        p.renderOutput(cb2, 192, 1.f);
        assert(cb2[47 * 2] == 0 && cb2[47 * 2 + 1] == 0);
        assert(cb2[48 * 2] == 0 && cb2[48 * 2 + 1] == 0);
        assert(maxStepDiff(cb2, 192) <= 400); // 16000 / 48 ~= 334

        // Second consecutive starved callback: still same starvation episode (events == 1).
        int16_t cb3[192 * 2]{};
        p.renderOutput(cb3, 192, 1.f);
        for (int16_t v : cb3) assert(v == 0);
        const auto s = p.starvationStats();
        assert(s.events == 1 && s.callbacks == 2 && s.zeroFrames == 144 + 192);

        // Resume: smooth ramp-in from 0 to 16000 over 48 frames.
        assert(p.queueFrame(dc, 240));
        int16_t cb4[192 * 2]{};
        p.renderOutput(cb4, 192, 1.f);
        assert(std::abs(cb4[0]) <= 400);
        assert(cb4[47 * 2] == 16000 && cb4[47 * 2 + 1] == -16000);
        assert(maxStepDiff(cb4, 192) <= 400);
    }

    // 5) Full callback starvation right after non-zero audio ramps down from last output.
    {
        SpeakerPlaybackPipeline p;
        int16_t dc[240 * 2];
        for (int i = 0; i < 240; ++i) {
            dc[i * 2] = 14400;
            dc[i * 2 + 1] = -14400;
        }
        assert(p.queueFrame(dc, 240));
        int16_t cb1[240 * 2]{};
        p.renderOutput(cb1, 240, 1.f);
        assert(p.queuedFrames() == 0);

        int16_t cb2[240 * 2]{};
        p.renderOutput(cb2, 240, 1.f);
        // Should decay from 14400 to 0 over 48 frames instead of jumping 14400 -> 0.
        assert(cb2[0] > 13000 && cb2[47 * 2] == 0);
        assert(std::abs(14400 - cb2[0]) <= 400);
        assert(maxStepDiff(cb2, 240) <= 400);
    }

    // 5b) Partial starvation with only 1 frame left still ramps over ~48 frames across callback boundary.
    {
        SpeakerPlaybackPipeline p;
        int16_t dc[240 * 2];
        for (int i = 0; i < 240; ++i) {
            dc[i * 2] = 16000;
            dc[i * 2 + 1] = -16000;
        }
        assert(p.queueFrame(dc, 240));
        int16_t cb1[239 * 2]{};
        p.renderOutput(cb1, 239, 1.f);
        assert(p.queuedFrames() == 1);

        int16_t cb2[192 * 2]{};
        p.renderOutput(cb2, 192, 1.f);
        // Boundary step from cb1's last stereo frame to cb2's first stereo frame must be bounded.
        assert(std::abs(int(cb2[0]) - int(cb1[238 * 2])) <= 400);
        assert(std::abs(int(cb2[1]) - int(cb1[238 * 2 + 1])) <= 400);
        assert(maxStepDiff(cb2, 192) <= 400);
        assert(cb2[47 * 2] == 0 && cb2[47 * 2 + 1] == 0);
        assert(cb2[48 * 2] == 0 && cb2[48 * 2 + 1] == 0);
    }

    // 6) RawPCM PLC-to-real boundary crossfade prevents step discontinuity.
    {
        SpeakerPlaybackPipeline p;
        std::vector<int16_t> realPcm(240 * 2);
        for (int i = 0; i < 240; ++i) {
            realPcm[i * 2] = 12000;
            realPcm[i * 2 + 1] = -12000;
        }
        std::vector<uint8_t> rawBytes;
        encodePcm16Le(realPcm, rawBytes);

        int16_t decoded[960]{};
        assert(p.decodeRawPcm(rawBytes.data(), static_cast<int>(rawBytes.size()), 240, decoded));
        // Run 4 PLC frames so PLC fades completely to 0.
        for (int k = 0; k < 4; ++k) {
            assert(p.decodeRawPcm(nullptr, 0, 240, decoded));
        }
        assert(decoded[239 * 2] == 0 && decoded[239 * 2 + 1] == 0);

        // Next real packet should crossfade smoothly from 0 to 12000 over 48 frames.
        assert(p.decodeRawPcm(rawBytes.data(), static_cast<int>(rawBytes.size()), 240, decoded));
        assert(std::abs(decoded[0]) <= 300);
        assert(decoded[48 * 2] == 12000 && decoded[48 * 2 + 1] == -12000);
        assert(maxStepDiff(decoded, 240) <= 300);
    }

    // 7) Drift hint time-constant parity and +/-0.15% bound between 5ms and 10ms ticks.
    {
        SpeakerPlaybackPipeline p5, p10;
        for (int i = 0; i < 200; ++i) {
            p5.updateBufferHint(48 * 80, 48 * 70, 240);
            p5.updateBufferHint(48 * 80, 48 * 70, 240);
            p10.updateBufferHint(48 * 80, 48 * 70, 480);
        }
        assert(std::abs(p5.driftRatio() - p10.driftRatio()) < 0.0001);
        assert(std::abs(p5.driftRatio() - 1.0) <= 0.0015);
    }

    std::printf("speaker_playback_test: ALL PASSED\n");
    return 0;
}
