#include "it_music.h"
#include "it_d_rm.h"
#include <string.h>

// it2play's driver hooks. One owner per process: initialise before CPAL starts,
// then only the render callback touches the replay globals.
bool openMixer(int32_t rate, int32_t frames) { return rate > 0 && frames > 0; }
void closeMixer(void) {}
void lockMixer(void) {}
void unlockMixer(void) {}

bool it_start(uint8_t *data, uint32_t size, uint32_t rate) {
    if (!Music_Init(rate, 512, DRIVER_SB16MMX) ||
        Music_LoadFromData(data, size) != LOAD_OK || !Song.Loaded) return false;
    Music_PlaySong(0);
    return Song.Playing;
}

static void mute(uint64_t mask) {
    for (unsigned i = 0; i < MAX_HOST_CHANNELS; i++) {
        Song.Header.ChnlPan[i] &= 127;
        if (mask & (UINT64_C(1) << i)) Song.Header.ChnlPan[i] |= 128;
    }
    // Include detached voices from New Note Actions and sustained notes.
    for (unsigned i = 0; i < Driver.NumChannels; i++) {
        slaveChn_t *s = &sChn[i];
        if (!(s->Flags & SF_CHAN_ON)) continue;
        if (mask & (UINT64_C(1) << (s->HostChnNum & 63)))
            s->Flags |= SF_CHN_MUTED;
        else
            s->Flags &= ~SF_CHN_MUTED;
        s->Flags |= SF_UPDATE_MIXERVOL | SF_RECALC_VOL;
    }
}

extern uint16_t SB16MMX_TickPhase(void);

typedef struct { uint8_t sample, note, volume, pan; } Channel;
typedef struct {
    uint16_t order, pattern, row, speed, tempo, voices, ticks_left, tick_phase;
    Channel channel[64];
} Status;
_Static_assert(sizeof(Status) == 272, "Rust Status ABI");

void it_render(int16_t *out, int32_t frames, uint64_t mask, Status *state) {
    static uint64_t previous;
    static bool first = true;
    if (first || mask != previous) {
        mute(mask);
        previous = mask;
        first = false;
    }
    Music_FillAudioBuffer(out, frames);
    *state = (Status){ Song.CurrentOrder, Song.CurrentPattern, Song.CurrentRow,
                       Song.CurrentSpeed, Song.Tempo, 0, Song.CurrentTick,
                       SB16MMX_TickPhase(), {{0}} };
    for (unsigned i = 0; i < Driver.NumChannels; i++) {
        slaveChn_t *s = &sChn[i];
        if (!(s->Flags & SF_CHAN_ON) || (s->Flags & SF_NOTE_STOP)) continue;
        state->voices++;
        Channel *c = &state->channel[s->HostChnNum & 63];
        uint8_t volume = (s->Flags & SF_CHN_MUTED) ? 0 : s->FinalVol128;
        if (!c->sample || volume > c->volume)
            *c = (Channel){s->Smp + 1, s->Note, volume, s->FinalPan};
    }
}
