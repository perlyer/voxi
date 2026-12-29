#ifndef VOXI_CAPTURE_H
#define VOXI_CAPTURE_H

#include <stddef.h>
#include <stdint.h>

typedef struct voxi_capture_session voxi_capture_session;
/* Event kinds 1-5 are stable; kind 6 (deviceObserved) reports a device endpoint.
 * For device observations and device-change boundaries, detail is AudioObjectID.
 *
 * A capture run starts at generation 1. Generation advances by one only after a
 * successful microphone rebind. The microphone DeviceChanged and Gap callbacks
 * for that rebind carry the new generation, and all subsequently accepted PCM
 * from the replacement microphone carries the same generation. PCM from the old
 * stream is suppressed after stop/quiescence and must not be delivered as part of
 * the new generation. System-audio capture remains associated with the current
 * run generation and is not rebound when the microphone changes. */
typedef void (*voxi_capture_event_cb)(void *context, uint32_t kind, uint32_t role, uint64_t timestamp_ns, uint32_t detail, uint32_t channels, uint64_t generation);
typedef void (*voxi_capture_pcm_cb)(void *context, uint32_t role, const float *samples, uint32_t sample_count, uint64_t timestamp_ns, uint64_t generation);

/* Returns NULL if event_callback or pcm_callback is NULL. */
voxi_capture_session *voxi_capture_create(void *context, voxi_capture_event_cb event_callback, voxi_capture_pcm_cb pcm_callback);
void voxi_capture_set_microphone(voxi_capture_session *session, const char *microphone_uid);
int32_t voxi_capture_start(voxi_capture_session *session);
/* Returns zero only after capture callbacks are quiescent. On a non-zero return,
 * the caller must retain both this session and its callback context and may retry. */
int32_t voxi_capture_stop(voxi_capture_session *session);
/* The caller must pass only a session whose voxi_capture_stop call returned zero.
 * This function does not stop capture; destroying a non-quiescent session is invalid. */
void voxi_capture_destroy(voxi_capture_session *session);

/* Screen capture & OCR (returns 0 on success, 2 when frontmost app is excluded,
 * -2 on permission denied, -3 on capture error). */
int32_t voxi_screen_capture_frame(
    int32_t scope_active_window,
    uint32_t max_dimension,
    const char *excluded_apps,
    uint8_t **out_rgba,
    size_t *out_len,
    uint32_t *out_width,
    uint32_t *out_height,
    char **out_app_name,
    char **out_window_title
);
void voxi_screen_free_frame(uint8_t *rgba, char *app_name, char *window_title);
int32_t voxi_screen_ocr_image(const uint8_t *image_bytes, size_t image_len, char **out_text);
void voxi_screen_free_text(char *text);

int32_t voxi_apple_intelligence_available(void);
int32_t voxi_apple_intelligence_generate(
    const char *system_prompt,
    const char *user_prompt,
    char **out_text,
    char **out_error
);
void voxi_apple_intelligence_free(char *ptr);

/* Calendar & native macOS notifications. */
int32_t voxi_calendar_fetch_events(
    int64_t from_ms,
    int64_t to_ms,
    int32_t request_access,
    char **out_json,
    char **out_error
);
void voxi_calendar_free(char *ptr);
int32_t voxi_send_notification(const char *title, const char *body);

/* Mic-only dictation capture (AVAudioEngine, no ScreenCaptureKit). */
typedef struct voxi_mic_session voxi_mic_session;
typedef void (*voxi_mic_pcm_cb)(void *context, const float *samples, uint32_t sample_count, uint32_t sample_rate);

/* Returns NULL if pcm_callback is NULL. */
voxi_mic_session *voxi_mic_create(void *context, voxi_mic_pcm_cb pcm_callback);
void voxi_mic_set_microphone(voxi_mic_session *session, const char *microphone_uid);
int32_t voxi_mic_start(voxi_mic_session *session);
/* Returns zero only after all in-flight PCM tap callbacks have finished. */
int32_t voxi_mic_stop(voxi_mic_session *session);
void voxi_mic_destroy(voxi_mic_session *session);

#endif
