// C interface of crates/holycrop-mobile. Mirrors src/ffi.rs; change both together.
#ifndef HOLYCROP_MOBILE_H
#define HOLYCROP_MOBILE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define HC_MAX_PEOPLE 16

typedef struct HcSession HcSession;

typedef struct {
    double x, y, w, h;
} HcRect;

typedef struct {
    uint64_t id;
    HcRect rect;
    bool is_target;
} HcPerson;

typedef struct {
    int32_t status; // 0 idle, 1 locked, 2 searching, 3 fallback
    float inference_ms;
    uint64_t missed_taps;
    bool ai_ok;
    uint32_t people_count;
    HcPerson people[HC_MAX_PEOPLE];
} HcSnapshot;

const char *hc_last_error(void);

HcSession *hc_session_new(const char *data_dir);
HcSession *hc_session_fork(const HcSession *session);
void hc_session_free(HcSession *session);

bool hc_model_installed(const HcSession *session);
uint64_t hc_model_bytes(const HcSession *session);
bool hc_model_download(const HcSession *session, void (*progress)(void *, uint64_t), void *context);
bool hc_model_load(const HcSession *session);

void hc_analysis_size(uint32_t width, uint32_t height, uint32_t *out_width, uint32_t *out_height);
bool hc_wants_frame(const HcSession *session, double pts);
bool hc_analyze(const HcSession *session, const uint8_t *bgra, uint32_t width, uint32_t height,
                size_t stride, double pts);
bool hc_viewport(const HcSession *session, uint32_t width, uint32_t height, double pts, HcRect *out);
void hc_snapshot(const HcSession *session, HcSnapshot *out);

void hc_tap(const HcSession *session, double x, double y);
void hc_follow_auto(const HcSession *session);
void hc_set_framing(const HcSession *session, int32_t aspect, double zoom);
void hc_reset(const HcSession *session, bool clip);

#endif
