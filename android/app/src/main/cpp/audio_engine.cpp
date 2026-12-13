#include "audio_engine.h"
#include <android/log.h>
#include <algorithm>
#include <atomic>
#include <chrono>
#include <cmath>
#include <linux/futex.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>
#include <utility>

#define WREN_LOGI(...) __android_log_print(ANDROID_LOG_INFO, "WrenAudio", __VA_ARGS__)
#define WREN_LOGW(...) __android_log_print(ANDROID_LOG_WARN, "WrenAudio", __VA_ARGS__)
#define WREN_LOGE(...) __android_log_print(ANDROID_LOG_ERROR, "WrenAudio", __VA_ARGS__)

namespace {
constexpr int Rate = 48000;
constexpr uint32_t PlaybackCapacity = 8192;
constexpr int MaxResampledFrames = 480 + 8;
static_assert(sizeof(std::atomic<uint32_t>) == sizeof(uint32_t));
static_assert(alignof(std::atomic<uint32_t>) >= alignof(uint32_t));
static_assert(std::atomic<bool>::is_always_lock_free);
bool validFormat(int samples, bool raw) {
    return samples == 240 || (samples == 480 && !raw);
}
static_assert(std::atomic<float>::is_always_lock_free);
}

AudioEngine::AudioEngine() : worker_(&AudioEngine::recover, this) {}

AudioEngine::~AudioEngine() {
    {
        std::lock_guard lock(mutex_);
        std::scoped_lock dataLocks(micReadMutex_, speakerWriteMutex_);
        shutdown_ = true;
        closeStreams();
        if (encoder_) opus_encoder_destroy(encoder_);
        if (decoder_) opus_decoder_destroy(decoder_);
    }
    recovery_->wake.notify_one();
    worker_.join();
}

AudioProfile AudioEngine::profile() const {
    if (mic_.samples && speaker_.samples) return AudioProfile::FullDuplexAec;
    if (mic_.samples) return AudioProfile::MicOnly;
    return speaker_.samples ? AudioProfile::SpeakerOnly : AudioProfile::Idle;
}

bool AudioEngine::startMic(int samples, bool raw, bool suppression, float gainDb) {
    std::lock_guard lock(mutex_);
    if (!validFormat(samples, raw)) return false;
    if (mic_.samples == samples && mic_.raw == raw && suppression_ == suppression) {
        setMicGain(gainDb);
        return input_ != nullptr;
    }
    OpusEncoder* next = nullptr;
    if (!raw) {
        int err;
        const bool voice = samples == 480;
        next = opus_encoder_create(Rate, 1,
                                   voice ? OPUS_APPLICATION_VOIP : OPUS_APPLICATION_RESTRICTED_LOWDELAY,
                                   &err);
        if (!next || err != OPUS_OK) {
            if (next) opus_encoder_destroy(next);
            return false;
        }
        opus_encoder_ctl(next, OPUS_SET_BITRATE(64000));
        if (voice) {
            opus_encoder_ctl(next, OPUS_SET_SIGNAL(OPUS_SIGNAL_VOICE));
            opus_encoder_ctl(next, OPUS_SET_INBAND_FEC(1));
            opus_encoder_ctl(next, OPUS_SET_PACKET_LOSS_PERC(10));
            opus_encoder_ctl(next, OPUS_SET_DTX(1));
        }
    }
    std::scoped_lock dataLocks(micReadMutex_, speakerWriteMutex_);
    if (encoder_) opus_encoder_destroy(encoder_);
    encoder_ = next;
    mic_ = {samples, raw};
    suppression_ = suppression;
    setMicGain(gainDb);
    return switchStreams();
}

bool AudioEngine::stopMic() {
    std::lock_guard lock(mutex_);
    wakeMicWaiters();
    if (!mic_.samples) return true;
    std::scoped_lock dataLocks(micReadMutex_, speakerWriteMutex_);
    mic_ = {};
    if (encoder_) opus_encoder_destroy(std::exchange(encoder_, nullptr));
    return switchStreams();
}

bool AudioEngine::startSpeaker(int samples, bool raw) {
    std::lock_guard lock(mutex_);
    if (!validFormat(samples, raw)) return false;
    if (speaker_.samples == samples && speaker_.raw == raw) return output_ != nullptr;
    OpusDecoder* next = nullptr;
    if (!raw) {
        int err;
        next = opus_decoder_create(Rate, 2, &err);
        if (!next || err != OPUS_OK) {
            if (next) opus_decoder_destroy(next);
            return false;
        }
    }
    std::scoped_lock dataLocks(micReadMutex_, speakerWriteMutex_);
    if (decoder_) opus_decoder_destroy(decoder_);
    decoder_ = next;
    speaker_ = {samples, raw};
    return switchStreams();
}

bool AudioEngine::stopSpeaker() {
    std::lock_guard lock(mutex_);
    if (!speaker_.samples) return true;
    std::scoped_lock dataLocks(micReadMutex_, speakerWriteMutex_);
    speaker_ = {};
    if (decoder_) opus_decoder_destroy(std::exchange(decoder_, nullptr));
    return switchStreams();
}

void AudioEngine::setRecoveryPaused(bool paused) {
    {
        std::lock_guard lock(mutex_);
        recoveryPaused_ = paused;
    }
    if (!paused) {
        recovery_->wake.notify_one();
    }
}

void AudioEngine::setMicGain(float db) {
    gain_.store(std::pow(10.f, std::clamp(std::isfinite(db) ? db : 0.f, -12.f, 24.f) / 20.f),
                std::memory_order_relaxed);
}


void AudioEngine::setSpeakerGain(float gain) {
    speakerGain_.store(std::isfinite(gain) ? std::clamp(gain, 0.f, 1.f) : 1.f,
                       std::memory_order_relaxed);
}

int AudioEngine::queuedSpeakerFrames() const {
    const auto samples = playback_.size();
    // An observer can race the consumer or a ring reset.
    return samples <= PlaybackCapacity ? static_cast<int>(samples) / 2 : 0;
}

bool AudioEngine::switchStreams() {
    closeStreams();
    const auto p = profile();
    if (p == AudioProfile::Idle) {
        retryPending_ = false;
        return true;
    }
    const uint64_t generation = ++streamGeneration_;
    micSamplesAtomic_.store(mic_.samples, std::memory_order_relaxed);
    if ((mic_.samples && !openStream(true, p, generation)) ||
        (speaker_.samples && !openStream(false, p, generation))) {
        closeStreams();
        retryPending_ = true;
        return false;
    }
    retryPending_ = false;
    return true;
}

bool AudioEngine::openStream(bool input, AudioProfile p, uint64_t generation) {
    oboe::AudioStreamBuilder builder;
    builder.setDirection(input ? oboe::Direction::Input : oboe::Direction::Output);
    builder.setSampleRate(Rate);
    builder.setSampleRateConversionQuality(oboe::SampleRateConversionQuality::Medium);
    builder.setFormat(oboe::AudioFormat::I16);
    builder.setFormatConversionAllowed(true);
    builder.setChannelConversionAllowed(true);
    const int channels = input ? 1 : 2;
    builder.setChannelCount(channels);
    builder.setDataCallback(this);
    builder.setErrorCallback(std::make_shared<StreamErrorForwarder>(recovery_, generation));
    const bool call = p == AudioProfile::FullDuplexAec;
    if (input) {
        builder.setInputPreset(call && suppression_ ? oboe::InputPreset::VoiceCommunication
                                                    : oboe::InputPreset::Generic);
    } else {
        builder.setUsage(call ? oboe::Usage::VoiceCommunication : oboe::Usage::Media);
        builder.setContentType(call ? oboe::ContentType::Speech : oboe::ContentType::Music);
    }
    auto& stream = input ? input_ : output_;
    const char* direction = input ? "input" : "output";
    struct Attempt {
        oboe::AudioApi api;
        oboe::SharingMode sharing;
        oboe::PerformanceMode performance;
    };
    constexpr Attempt attempts[] = {
        {oboe::AudioApi::Unspecified, oboe::SharingMode::Exclusive, oboe::PerformanceMode::LowLatency},
        {oboe::AudioApi::Unspecified, oboe::SharingMode::Shared, oboe::PerformanceMode::LowLatency},
        {oboe::AudioApi::Unspecified, oboe::SharingMode::Shared, oboe::PerformanceMode::None},
        {oboe::AudioApi::OpenSLES, oboe::SharingMode::Shared, oboe::PerformanceMode::None},
    };
    for (const auto& attempt : attempts) {
        if (!input && attempt.sharing == oboe::SharingMode::Exclusive) continue;
        builder.setAudioApi(attempt.api);
        builder.setSharingMode(attempt.sharing);
        builder.setPerformanceMode(attempt.performance);
        const auto result = builder.openStream(stream);
        if (result != oboe::Result::OK) {
            WREN_LOGW("Oboe %s openStream failed: api=%d sharing=%d perf=%d error=%s",
                      direction, static_cast<int>(attempt.api), static_cast<int>(attempt.sharing),
                      static_cast<int>(attempt.performance), oboe::convertToText(result));
            continue;
        }
        if (stream->getChannelCount() != channels) {
            WREN_LOGW("Oboe %s channel mismatch: expected=%d actual=%d",
                      direction, channels, stream->getChannelCount());
            stream->close();
            stream.reset();
            continue;
        }
        if (!input) {
            const int burst = stream->getFramesPerBurst();
            const int capacity = stream->getBufferCapacityInFrames();
            if (burst > 0 && capacity >= burst) {
                (void)stream->setBufferSizeInFrames(burst + std::min(burst, capacity - burst));
            }
            latencyTuner_ = std::make_unique<oboe::LatencyTuner>(*stream);
        }
        const auto startResult = stream->requestStart();
        if (startResult != oboe::Result::OK) {
            WREN_LOGW("Oboe %s requestStart failed: api=%d perf=%d error=%s",
                      direction, static_cast<int>(stream->getAudioApi()),
                      static_cast<int>(attempt.performance), oboe::convertToText(startResult));
            stream->close();
            if (!input) latencyTuner_.reset();
            stream.reset();
            continue;
        }
        WREN_LOGI("Oboe %s started: api=%d sharing=%d rate=%d ch=%d fmt=%d burst=%d cap=%d buffer=%d",
                  direction, static_cast<int>(stream->getAudioApi()),
                  static_cast<int>(stream->getSharingMode()), stream->getSampleRate(),
                  stream->getChannelCount(), static_cast<int>(stream->getFormat()),
                  stream->getFramesPerBurst(), stream->getBufferCapacityInFrames(),
                  stream->getBufferSizeInFrames());
        return true;
    }
    WREN_LOGE("All Oboe %s open attempts failed", direction);
    return false;
}

void AudioEngine::closeStreams() {
    ++streamGeneration_;
    micSamplesAtomic_.store(0, std::memory_order_relaxed);
    wakeMicWaiters();
    for (auto* stream : {&input_, &output_}) {
        if (*stream) {
            if ((*stream)->getState() != oboe::StreamState::Closed) {
                (*stream)->requestStop();
                (*stream)->close();
            }
            if (stream == &output_) latencyTuner_.reset();
            stream->reset();
        }
    }
    capture_.clear();
    playback_.clear();
    std::fill_n(lastSpeakerPcm_, 960, 0);
    plcFade_ = 1.f;
    hasSpeakerHistory_ = false;
    speakerPhase_ = driftErrorMs_ = driftIntegral_ = 0.;
    driftRatio_ = 1.;
    lastMicSilent_.store(false, std::memory_order_relaxed);
    micPeak_.store(0, std::memory_order_relaxed);
    speakerPeak_.store(0, std::memory_order_relaxed);
}

void AudioEngine::recover() {
    using namespace std::chrono_literals;
    std::unique_lock lock(mutex_);
    while (!shutdown_) {
        recovery_->wake.wait_for(lock, 250ms, [this] {
            return shutdown_ ||
                   (!recoveryPaused_ &&
                    (retryPending_ ||
                     (streamGeneration_ > 0 &&
                      recovery_->failedGeneration.load(std::memory_order_acquire) ==
                          streamGeneration_)));
        });
        if (shutdown_) break;
        if (recoveryPaused_) continue;
        const bool genFailed =
            streamGeneration_ > 0 &&
            recovery_->failedGeneration.exchange(0, std::memory_order_acq_rel) == streamGeneration_;
        if (!retryPending_ && !genFailed) continue;
        bool failed = false;
        if (profile() != AudioProfile::Idle) {
            const auto isDown = [](const std::shared_ptr<oboe::AudioStream>& s) {
                if (!s) return true;
                const auto state = s->getState();
                return state == oboe::StreamState::Closed ||
                       state == oboe::StreamState::Disconnected;
            };
            const bool needsRecover = retryPending_ ||
                                      (mic_.samples && isDown(input_)) ||
                                      (speaker_.samples && isDown(output_));
            if (needsRecover) {
                std::scoped_lock dataLocks(micReadMutex_, speakerWriteMutex_);
                failed = !switchStreams();
            }
        }
        retryPending_ = failed;
        if (failed) {
            recovery_->wake.wait_for(lock, 500ms, [this] {
                return shutdown_ || recoveryPaused_;
            });
        }
    }
}

oboe::DataCallbackResult AudioEngine::onAudioReady(oboe::AudioStream* stream, void* data, int32_t frames) {
    int peak = 0;
    if (stream->getDirection() == oboe::Direction::Input) {
        const auto* in = static_cast<const int16_t*>(data);
        const float gain = gain_.load(std::memory_order_relaxed);
        int16_t scratch[512];
        int offset = 0;
        while (offset < frames) {
            const int chunk = std::min(frames - offset, 512);
            for (int i = 0; i < chunk; ++i) {
                const float x = in[offset + i] * gain;
                const float a = std::abs(x);
                const float y = a <= 24576.f ? a :
                    24576.f + 8191.f * (a - 24576.f) / (8191.f + a - 24576.f);
                const auto sample = static_cast<int16_t>(std::copysign(y, x));
                scratch[i] = sample;
                peak = std::max(peak, std::abs(int(sample)));
            }
            capture_.push(scratch, chunk);
            offset += chunk;
        }
        // Pair the publication of the ring write with the waiter's registration/recheck.
        std::atomic_thread_fence(std::memory_order_seq_cst);
        const int samples = micSamplesAtomic_.load(std::memory_order_relaxed);
        if (samples > 0 && capture_.size() >= static_cast<uint32_t>(samples) &&
            micWaiters_.load(std::memory_order_acquire) > 0) {
            micSeq_.fetch_add(1, std::memory_order_release);
            (void)syscall(SYS_futex, &micSeq_, FUTEX_WAKE_PRIVATE, 1);
        }
        micPeak_.store(peak / 32768.f, std::memory_order_relaxed);
    } else {
        auto* pcm = static_cast<int16_t*>(data);
        if (latencyTuner_) (void)latencyTuner_->tune();
        const uint32_t count = frames * 2;
        const auto copied = playback_.pop(pcm, count);
        const float gain = speakerGain_.load(std::memory_order_relaxed);
        if (gain == 0.f) {
            std::fill_n(pcm, count, 0);
        } else {
            std::fill(pcm + copied, pcm + count, 0);
            for (uint32_t i = 0; i < copied; ++i) {
                pcm[i] = static_cast<int16_t>(pcm[i] * gain);
                peak = std::max(peak, std::abs(int(pcm[i])));
            }
        }
        speakerPeak_.store(peak / 32768.f, std::memory_order_relaxed);
    }
    return oboe::DataCallbackResult::Continue;
}

void AudioEngine::wakeMicWaiters() {
    micSeq_.fetch_add(1, std::memory_order_release);
    if (micWaiters_.load(std::memory_order_acquire) > 0) {
        (void)syscall(SYS_futex, &micSeq_, FUTEX_WAKE_PRIVATE, INT32_MAX);
    }
}

int AudioEngine::waitReadMic(uint8_t* dst, int capacity, int timeoutMs) {
    int bytes = readMic(dst, capacity);
    if (bytes || timeoutMs <= 0) return bytes;

    const auto seen = micSeq_.load(std::memory_order_acquire);
    micWaiters_.fetch_add(1, std::memory_order_seq_cst);
    bytes = readMic(dst, capacity);
    if (!bytes) {
        // C++20 atomic::wait has no deadline. Use the Android futex directly so
        // cancellation before waiter registration or stalled hardware cannot hang a join.
        const timespec timeout{timeoutMs / 1000, (timeoutMs % 1000) * 1000000L};
        (void)syscall(SYS_futex, &micSeq_, FUTEX_WAIT_PRIVATE, seen, &timeout, nullptr, 0);
        bytes = readMic(dst, capacity);
    }
    micWaiters_.fetch_sub(1, std::memory_order_release);
    return bytes;
}

int AudioEngine::readMic(uint8_t* dst, int capacity) {
    std::unique_lock lock(micReadMutex_, std::try_to_lock);
    if (!lock.owns_lock()) return 0;
    const int n = mic_.samples;
    if (!n || !micSamplesAtomic_.load(std::memory_order_relaxed) ||
        capacity <= 0 || (mic_.raw && capacity < n * 2)) return 0;
    int16_t pcm[480];
    if (!capture_.pop(pcm, n, true)) return 0;
    const bool quiet = std::none_of(pcm, pcm + n, [](int16_t x) { return std::abs(int(x)) >= 26; });
    if (!mic_.raw) {
        const int bytes = opus_encode(encoder_, pcm, n, dst, capacity);
        lastMicSilent_.store(quiet || (bytes > 0 && bytes <= 2), std::memory_order_relaxed);
        return std::max(0, bytes);
    }
    lastMicSilent_.store(quiet, std::memory_order_relaxed);
    for (int i = 0; i < n; ++i) {
        const auto sample = static_cast<uint16_t>(pcm[i]);
        dst[2 * i] = static_cast<uint8_t>(sample);
        dst[2 * i + 1] = static_cast<uint8_t>(sample >> 8);
    }
    return n * 2;
}

bool AudioEngine::writeSpeaker(const uint8_t* src, int bytes) {
    std::lock_guard lock(speakerWriteMutex_);
    return src && bytes > 0 && decodeSpeaker(src, bytes);
}

bool AudioEngine::writeSpeakerFec(const uint8_t* nextPacket, int bytes) {
    std::lock_guard lock(speakerWriteMutex_);
    if (!speaker_.raw && nextPacket && bytes > 0 && decodeSpeaker(nextPacket, bytes, true)) return true;
    return decodeSpeaker(nullptr, 0);
}

bool AudioEngine::speakerPlc() {
    std::lock_guard lock(speakerWriteMutex_);
    return decodeSpeaker(nullptr, 0);
}

void AudioEngine::updateSpeakerBufferHint(int totalBufferedFrames, int targetFrames) {
    std::lock_guard lock(speakerWriteMutex_);
    if (!speaker_.samples || totalBufferedFrames <= 0 || targetFrames <= 0) return;
    const double errorMs = (static_cast<double>(totalBufferedFrames) - targetFrames) / (Rate / 1000);
    // Follow persistent clock skew without changing pitch on each packet burst.
    driftErrorMs_ += .025 * (errorMs - driftErrorMs_);
    driftIntegral_ = std::clamp(driftIntegral_ + driftErrorMs_ * .000001, -.003, .003);
    const double command = std::clamp(driftErrorMs_ * .00010 + driftIntegral_, -.004, .004);
    driftRatio_ += .08 * (1. + command - driftRatio_);
}

bool AudioEngine::decodeSpeaker(const uint8_t* src, int bytes, bool fec) {
    const int n = speaker_.samples;
    // Do not advance decoder, PLC or resampler state for an unqueueable frame.
    if (!n || playback_.size() > PlaybackCapacity - 2 * MaxResampledFrames) return false;
    static std::atomic<int> decodeErrors{0};
    const auto shouldLogDecodeError = [] {
        int count = decodeErrors.load(std::memory_order_relaxed);
        while (count < 10) {
            if (decodeErrors.compare_exchange_weak(count, count + 1, std::memory_order_relaxed)) {
                return true;
            }
        }
        return false;
    };
    int16_t pcm[960];
    if (speaker_.raw) {
        if (src && bytes != n * 4) {
            if (shouldLogDecodeError()) {
                WREN_LOGW("Raw PCM speaker payload size mismatch: bytes=%d expected=%d", bytes, n * 4);
            }
            return false;
        }
        if (src) {
            for (int i = 0; i < n * 2; ++i) {
                pcm[i] = static_cast<int16_t>(src[2 * i] | (src[2 * i + 1] << 8));
            }
            std::copy_n(pcm, n * 2, lastSpeakerPcm_);
            plcFade_ = 1.f;
        } else if (plcFade_ <= 0.f) {
            std::fill_n(pcm, n * 2, 0);
        } else {
            constexpr float Pi = 3.14159265358979323846f;
            const float end = std::max(0.f, plcFade_ - (1.f / 3.f + 1.e-6f));
            const float startGain = .5f - .5f * std::cos(Pi * plcFade_);
            for (int i = 0; i < n; ++i) {
                const float t = static_cast<float>(i) / (n - 1);
                const float gain = .5f - .5f * std::cos(Pi * (plcFade_ + t * (end - plcFade_)));
                const float taper = .5f + .5f * std::cos(Pi * t);
                for (int ch = 0; ch < 2; ++ch) {
                    const float correction = (int(lastSpeakerPcm_[(n - 1) * 2 + ch]) -
                                              lastSpeakerPcm_[ch]) * startGain * taper;
                    pcm[i * 2 + ch] = static_cast<int16_t>(
                        std::clamp(lastSpeakerPcm_[i * 2 + ch] * gain + correction, -32768.f, 32767.f));
                }
            }
            plcFade_ = end;
        }
    } else {
        const int decoded = opus_decode(decoder_, src, bytes, pcm, n, fec ? 1 : 0);
        if (decoded != n) {
            if (shouldLogDecodeError()) {
                WREN_LOGW("Opus speaker decode failed: bytes=%d result=%d expectedFrames=%d",
                          bytes, decoded, n);
            }
            return false;
        }
    }
    return queueSpeaker(pcm, n);
}

bool AudioEngine::queueSpeaker(const int16_t* pcm, int frames) {
    // Two frames of constant lookbehind allow a symmetric cubic kernel even
    // at the packet boundary. Preserve four stereo samples and fractional phase.
    if (!hasSpeakerHistory_) {
        for (int i = 0; i < 4; ++i) std::copy_n(pcm, 2, speakerHistory_ + i * 2);
        hasSpeakerHistory_ = true;
    }
    int16_t out[MaxResampledFrames * 2];
    int count = 0;
    const bool nominal = std::abs(driftRatio_ - 1.) < 1.e-6;
    if (nominal && speakerPhase_ < 1.e-6) {
        std::copy_n(speakerHistory_ + 4, 4, out);
        std::copy_n(pcm, (frames - 2) * 2, out + 4);
        count = frames;
        speakerPhase_ = 0.;
    } else {
        const auto sample = [&](int index, int ch) -> double {
            return index < 0 ? speakerHistory_[(index + 4) * 2 + ch] : pcm[index * 2 + ch];
        };
        // Ease back to integer phase instead of snapping when drift settles.
        const int limit = nominal ? frames - static_cast<int>(speakerPhase_) : MaxResampledFrames;
        const double step = nominal ? (frames - speakerPhase_) / limit : driftRatio_;
        while (count < limit && (nominal || speakerPhase_ < frames)) {
            const int i = static_cast<int>(speakerPhase_);
            const double t = speakerPhase_ - i;
            for (int ch = 0; ch < 2; ++ch) {
                const double a = sample(i - 3, ch), b = sample(i - 2, ch);
                const double c = sample(i - 1, ch), d = sample(i, ch);
                const double x = b + .5 * t * (c - a + t * (2 * a - 5 * b + 4 * c - d +
                                                           t * (3 * (b - c) + d - a)));
                out[count * 2 + ch] = static_cast<int16_t>(std::clamp(x, -32768., 32767.));
            }
            ++count;
            speakerPhase_ += step;
        }
        speakerPhase_ = nominal ? 0. : std::max(0., speakerPhase_ - frames);
    }
    std::copy_n(pcm + (frames - 4) * 2, 8, speakerHistory_);
    return playback_.push(out, count * 2);
}
