#include "it_music.h"
#include "it_d_rm.h"
#include "it_m_eff.h"
#include <math.h>
#include <string.h>

// it2play's driver hooks. One owner per process: initialise before CPAL starts,
// then only the render callback touches the replay globals.
bool openMixer(int32_t rate, int32_t frames) { return rate > 0 && frames > 0; }
void closeMixer(void) {}
void lockMixer(void) {}
void unlockMixer(void) {}

extern uint16_t SB16MMX_TickPhase(void);
extern void Music_PlayFreeNote(hostChn_t *hc);

int32_t IT_Transport;
bool IT_Offline;
static uint16_t serial, new_row;
static uint8_t beat = 4;
static bool remute = true, once, ending;
// Channels where a free note is sliding to another, outside any pattern.
static uint64_t gliding;

// Notes, rows and MIDI clocks from the last render, in time order per kind.
enum { EV_ON = 1, EV_OFF, EV_CLOCK, EV_START, EV_STOP, EV_ROW, EV_END, EV_VOICE, EV_FILTER, EV_BYTES };
typedef struct {
    uint32_t offset; // frames from the start of this render
    uint8_t kind, host, midi, note, velocity, sample, instrument, program;
    uint16_t bank, row;
} Event;
_Static_assert(sizeof(Event) == 16, "Rust Event ABI");
static Event events[2048];
static uint32_t event_count;
static Event *event(uint8_t kind, uint32_t offset) {
    static Event spare;
    // Leave room for note-offs so that a burst cannot leave notes hanging.
    uint32_t limit = kind == EV_OFF ? 2048 : kind >= EV_VOICE ? 1024 : 1536;
    Event *e = event_count < limit ? &events[event_count++] : &spare;
    *e = (Event){ .offset = offset, .kind = kind };
    return e;
}
uint32_t it_events(const Event **out) {
    uint32_t n = event_count;
    event_count = 0;
    *out = events;
    return n;
}

// One sounding note for each host channel and each MIDI-only voice.
typedef struct {
    bool on;
    uint8_t host, midi, note, level, pan;
    int16_t pitch;
    uint32_t full; // the volume that counts as full expression
    double base;   // the frequency of the note as it was written
} Held;
static Held held_host[64], held_midi[MAX_SLAVE_CHANNELS];
// Tells apart two notes of one channel at the same pitch.
static uint16_t identity(const Held *h) {
    return h >= held_midi && h < held_midi + MAX_SLAVE_CHANNELS ? 64 + (h - held_midi) : h - held_host;
}
static void release(Held *h, uint32_t offset) {
    if (!h->on) return;
    Event *e = event(EV_OFF, offset);
    e->host = h->host; e->midi = h->midi; e->note = h->note;
    e->bank = identity(h);
    h->on = false;
}
// What the mixer would do with this voice now: its distance from the written
// note in 1/256 semitones, its level against `full`, and its pan position.
static bool follow(Held *h, const slaveChn_t *s) {
    int16_t pitch = h->pitch;
    if (s->Frequency > 0 && h->base > 0) {
        // Frequencies are whole numbers, so one apart is the same note.
        double v = fabs(s->Frequency - h->base) <= 1 ? 0 : 12 * 256 * log2(s->Frequency / h->base);
        pitch = (int16_t)lround(fmax(-32000, fmin(32000, v)));
    }
    bool muted = Song.Header.ChnlPan[h->host] & 128;
    uint32_t level = muted || !h->full ? 0 : (s->FinalVol32768 * 127u + h->full / 2) / h->full;
    if (level > 127) level = 127;
    uint8_t pan = s->FinalPan > 64 ? 64 : s->FinalPan == 64 ? 127 : s->FinalPan * 2;
    bool changed = pitch != h->pitch || level != h->level || pan != h->pan;
    h->pitch = pitch; h->level = level; h->pan = pan;
    return changed;
}
static Event *voice(const Held *h, uint32_t offset) {
    Event *e = event(EV_VOICE, offset);
    e->host = h->host; e->midi = h->midi; e->note = h->note;
    e->velocity = h->level; e->sample = h->pan;
    e->row = (uint16_t)h->pitch;
    e->bank = identity(h);
    return e;
}
// Whether the row that starts a note also makes it louder.
static bool rising(const hostChn_t *hc) {
    if (hc->Cmd == 4 || hc->Cmd == 11 || hc->Cmd == 12) { // Dxy, Kxy, Lxy
        uint8_t v = hc->CmdVal ? hc->CmdVal : hc->EfxMem_DKL;
        if (v > 15 && (!(v & 15) || (v & 15) == 15)) return true;
    }
    uint8_t v = (hc->NotePackMask & 0x44) ? hc->RawVolColumn : 0;
    return (v >= 65 && v <= 74) || (v >= 85 && v <= 94);
}
static uint8_t velocity(uint32_t volume) {
    volume = volume * 127 / (128 * 128);
    return volume ? (volume > 127 ? 127 : volume) : 1;
}
static void press(Held *h, slaveChn_t *s, uint8_t midi, uint32_t offset) {
    release(h, offset);
    if ((s->Flags & SF_CHN_MUTED) || s->Note >= 120) return;
    const hostChn_t *hc = s->HostChnPtr;
    uint32_t most = (uint32_t)s->ChnVol * s->SmpVol * Song.GlobalVolume / 64;
    uint32_t volume = (uint32_t)s->VolSet * s->ChnVol * s->SmpVol / 4096 * Song.GlobalVolume;
    // A fade-in has to strike at full strength and leave the rest to expression.
    bool fade = hc && (!s->VolSet || rising(hc));
    // An instrument can play a sample at another pitch than the note's own.
    uint8_t written = midi || !hc || hc->TranslatedNote >= 120 ? s->Note : hc->TranslatedNote;
    *h = (Held){ .on = true, .host = s->HostChnNum & 63, .midi = midi, .note = s->Note,
                 .full = (fade ? most : volume) * 2,
                 .base = s->SmpPtr ? s->SmpPtr->C5Speed * exp2((written - 60) / 12.) : 0 };
    follow(h, s);
    Event *e = voice(h, offset);
    e->instrument = 1; // a new note
    e->program = velocity(fade ? most : volume);
    e = event(EV_ON, offset);
    e->host = h->host; e->midi = midi; e->note = s->Note;
    e->velocity = velocity(volume);
    e->sample = s->Smp + 1; e->instrument = s->Ins == 255 ? 0 : s->Ins;
    e->program = 255; e->bank = 0xFFFF; e->row = identity(h);
    if (midi && s->Ins && s->Ins <= MAX_INSTRUMENTS) {
        const instrument_t *ins = &Song.Ins[s->Ins - 1];
        e->program = ins->MIDIProg; e->bank = ins->MIDIBank;
    }
}
static void update(Held *h, const slaveChn_t *s, uint32_t offset) {
    if (h->on && follow(h, s)) voice(h, offset);
}

// Zxx macros from the tick being prepared. They go out before its notes.
typedef struct { uint8_t host, midi, count, bytes[32]; } Macro;
static Macro macros[MAX_HOST_CHANNELS];
static uint32_t macro_count;
void IT_Macro(hostChn_t *hc, slaveChn_t *s, const char *text) {
    if (macro_count >= MAX_HOST_CHANNELS) return;
    Macro *m = &macros[macro_count];
    uint8_t midi = s ? (s->Smp == 100 ? s->MIDIChn : 0) : hc->MIDIChn;
    *m = (Macro){ .host = hc->HostChnNum & 63, .midi = midi <= 16 ? midi : 0 };
    uint8_t channel = m->midi ? m->midi - 1 : m->host & 15, value = 0, digits = 0;
    // Each macro is 32 bytes, so this can never write more than that.
    for (unsigned i = 0; i <= 32; i++) {
        char c = i < 32 ? text[i] : 0;
        int digit = c >= '0' && c <= '9' ? c - '0' : c >= 'A' && c <= 'F' ? c - 'A' + 10
                  : c == 'c' ? channel : -1;
        if (digit >= 0) {
            value = value << 4 | digit;
            if (++digits < 2) continue;
        }
        if (digits && m->count < 32) m->bytes[m->count++] = value;
        value = digits = 0;
        if (!c) break;
        if (digit >= 0 || c < 'a' || c > 'z') continue;
        if (c == 'z') value = hc->CmdVal;
        else if (c == 'o') value = hc->EfxMem_O;
        else if (!s) continue;
        else if (c == 'n') value = s->Note;
        else if (c == 'v') value = velocity((uint32_t)s->VolSet * s->ChnVol * s->SmpVol / 4096 * Song.GlobalVolume);
        else if (c == 'u') value = s->FinalVol128 > 127 ? 127 : s->FinalVol128;
        else if (c == 'x') value = s->Pan > 64 ? 64 : s->Pan == 64 ? 127 : s->Pan * 2;
        else if (c == 'h') value = m->host;
        else if (c == 'p') value = s->MIDIProg;
        else if (c == 'b') value = s->MIDIBank & 127;
        else if (c == 'a') value = s->MIDIBank >> 8 & 127;
        else continue;
        if (m->count < 32) m->bytes[m->count++] = value;
        value = 0;
    }
    if (m->count) macro_count++;
}
static void send_macros(uint32_t offset) {
    for (uint32_t i = 0; i < macro_count; i++) {
        const Macro *m = &macros[i];
        if (m->bytes[0] == 0xF0 && m->bytes[1] == 0xF0) { // the tracker's own filter
            if (m->count < 4 || m->bytes[2] > 1 || m->bytes[3] > 127) continue;
            Event *e = event(EV_FILTER, offset);
            e->host = m->host; e->midi = m->midi;
            e->note = m->bytes[2]; e->velocity = m->bytes[3];
            continue;
        }
        if (event_count + 4 > 1024) break; // all of it or nothing
        for (unsigned at = 0; at < m->count; at += 8) {
            unsigned n = m->count - at > 8 ? 8 : m->count - at;
            Event *e = event(EV_BYTES, offset);
            e->host = m->host; e->midi = m->midi;
            e->note = n | (at + n < m->count ? 128 : 0);
            memcpy(&e->velocity, m->bytes + at, n);
        }
    }
    macro_count = 0;
}

static uint8_t visited[MAX_ORDERS][(MAX_ROWS + 7) / 8];
// When exporting, stop instead of entering a place that was already played.
bool IT_OrderEntered(uint16_t order, uint16_t row) {
    if (!once || order >= MAX_ORDERS || row >= MAX_ROWS) return false;
    uint8_t *v = &visited[order][row / 8], bit = 1 << (row & 7);
    if (Song.StopSong || (*v & bit)) {
        IT_Transport = 0;
        ending = true;
        return true;
    }
    *v |= bit;
    return false;
}
void it_once(void) { once = IT_Offline = true; }
void IT_RowStarted(void) { new_row = 1; }

void IT_Tick(uint32_t offset, uint32_t frames) {
    static double phase;
    static bool started;
    if (IT_Transport == 0) started = false;
    else if (!started) {
        started = true;
        phase = 0;
        event(EV_START, offset);
    }
    if (ending) {
        event(EV_END, offset);
        ending = false;
    }
    if (new_row) {
        Event *e = event(EV_ROW, offset);
        e->bank = Song.CurrentOrder; e->row = Song.CurrentRow;
        e->note = Song.CurrentPattern;
        new_row = 0;
    }
    for (unsigned i = 0; gliding && i < 64; i++) {
        if (!(gliding >> i & 1)) continue;
        hostChn_t *hc = &hChn[i];
        slaveChn_t *s = hc->SlaveChnPtr;
        if (!s || !(hc->Flags & HF_CHAN_ON) || !(hc->Flags & HF_PITCH_SLIDE_ONGOING)) {
            gliding &= ~(UINT64_C(1) << i);
            continue;
        }
        int32_t now = s->Frequency;
        CommandG(hc);
        // The mixer has this tick's pitch. The next tick picks up the new one.
        if (!(s->Flags & SF_NOTE_STOP)) s->Frequency = now;
    }
    send_macros(offset);
    for (unsigned i = 0; i < 64; i++) {
        hostChn_t *hc = &hChn[i];
        slaveChn_t *s = hc->SlaveChnPtr;
        bool on = s && (hc->Flags & HF_CHAN_ON) && (s->Flags & SF_CHAN_ON) && s->Smp != 100 &&
                  !(s->HostChnNum & CHN_DISOWNED) && !(s->Flags & (SF_NOTE_STOP | SF_NOTE_OFF | SF_FADEOUT));
        if (!on) release(&held_host[i], offset);
        else if (s->Flags & SF_NEW_NOTE) press(&held_host[i], s, 0, offset);
        else update(&held_host[i], s, offset);
    }
    // The mixer only owns the first channels. The rest carry MIDI instruments.
    for (unsigned i = Driver.NumChannels; i < MAX_SLAVE_CHANNELS; i++) {
        slaveChn_t *s = &sChn[i];
        if (!(s->Flags & SF_CHAN_ON)) { release(&held_midi[i], offset); continue; }
        if (s->Flags & SF_NOTE_STOP) {
            release(&held_midi[i], offset);
            s->Flags = 0;
            continue;
        }
        if (s->Flags & SF_NEW_NOTE) {
            hostChn_t *hc = s->HostChnPtr;
            if (hc && hc->MIDIChn >= 1 && hc->MIDIChn <= 16) press(&held_midi[i], s, hc->MIDIChn, offset);
        } else update(&held_midi[i], s, offset);
        if (s->Flags & (SF_NOTE_OFF | SF_FADEOUT)) release(&held_midi[i], offset);
        s->Flags &= ~(SF_NEW_NOTE | SF_FREQ_CHANGE | SF_UPDATE_MIXERVOL | SF_PAN_CHANGED | SF_LOOP_CHANGED);
        s->Flags |= SF_RECALC_VOL; // global volume changes only reach the mixer's own
    }
    if (IT_Transport) {
        double step = 24. / (Song.CurrentSpeed * (double)beat), at;
        for (at = 0; phase + at < step; at++)
            event(EV_CLOCK, offset + (uint32_t)((phase + at) / step * frames));
        phase = phase + at - step;
    }
}

void it_play(int32_t mode, uint16_t order, uint16_t pattern, uint16_t row, uint16_t number) {
    bool playing = IT_Transport != 0;
    IT_Transport = 0;
    gliding = 0;
    macro_count = 0;
    for (unsigned i = 0; i < 64; i++) release(&held_host[i], 0);
    for (unsigned i = 0; i < MAX_SLAVE_CHANNELS; i++) release(&held_midi[i], 0);
    if (playing) event(EV_STOP, 0);
    Music_PlaySong(order);
    memset(visited, 0, sizeof visited);
    Song.StopSong = false;
    Song.CurrentPattern = pattern < MAX_PATTERNS ? pattern : 0;
    Song.NumberOfRows = 0;
    Song.BreakRow = row;
    IT_Transport = mode;
    serial = number;
    remute = true;
}

// Play a note without disturbing how the current pattern is being unpacked. With
// `glide` a note that is sounding slides to the new pitch, as Gxx does.
void it_note(uint8_t channel, uint8_t note, uint8_t number, uint8_t volume, bool sample, uint8_t glide) {
    hostChn_t *hc = &hChn[channel & 63];
    if (glide && note < 120 && (hc->Flags & HF_CHAN_ON) && hc->SlaveChnPtr) {
        uint8_t mask = hc->NotePackMask, translated = hc->TranslatedNote;
        uint8_t value = hc->CmdVal, memory = hc->EfxMem_EFG, compatible = hc->EfxMem_G_Compat;
        // Without an instrument it keeps its sample, so it can cross octaves.
        hc->NotePackMask = 0x11;
        hc->TranslatedNote = note;
        hc->CmdVal = glide;
        InitCommandG(hc);
        hc->NotePackMask = mask; hc->TranslatedNote = translated;
        hc->CmdVal = value; hc->EfxMem_EFG = memory; hc->EfxMem_G_Compat = compatible;
        gliding |= UINT64_C(1) << (channel & 63);
        return;
    }
    if (note >= 120 && !(hc->Flags & HF_CHAN_ON)) return;
    hostChn_t saved = *hc;
    hc->NotePackMask = note >= 120 ? 0x11 : 0x33;
    if (volume <= 64) hc->NotePackMask |= 0x44;
    hc->RawNote = note;
    if (note < 120) hc->Ins = number;
    hc->RawVolColumn = volume;
    hc->Cmd = hc->CmdVal = 0;
    hc->Flags |= HF_FREEPLAY_NOTE;
    if (note < 120 && (!number || number > 100)) {
        // nothing to play
    } else if (sample) {
        hc->TranslatedNote = note;
        if (note < 120) hc->Smp = number;
        hc->MIDIChn = 0;
        hc->Ins = 255;
        InitNoCommand(hc);
    } else {
        Music_PlayFreeNote(hc);
    }
    hc->Flags &= ~HF_FREEPLAY_NOTE;
    hc->NotePackMask = saved.NotePackMask;
    hc->RawNote = saved.RawNote;
    hc->Ins = saved.Ins;
    hc->RawVolColumn = saved.RawVolColumn;
    hc->Cmd = saved.Cmd; hc->CmdVal = saved.CmdVal;
}

static uint16_t get16(const uint8_t *p) { return p[0] | p[1] << 8; }
static uint32_t get32(const uint8_t *p) { return get16(p) | (uint32_t)get16(p + 2) << 16; }

// Live edits. The caller owns the data and keeps it until it is replaced.
void it_set_header(const uint8_t *p) {
    it_header_t *h = &Song.Header;
    bool level = h->GlobalVol != p[48];
    h->Flags = get16(p + 44);
    h->GlobalVol = p[48]; h->MixVolume = p[49];
    h->InitialSpeed = p[50] ? p[50] : 1;
    h->InitialTempo = p[51] < MIN_BPM ? MIN_BPM : p[51];
    h->PanSep = p[52];
    beat = p[30] ? p[30] : 4;
    for (unsigned i = 0; i < 64; i++) {
        uint8_t pan = p[64 + i] & 127, volume = p[128 + i];
        // Leave channels alone unless their own setting moved, since effects
        // may have changed the values that are in use.
        if ((h->ChnlPan[i] & 127) != pan) hChn[i].ChnPan = pan;
        if (h->ChnlVol[i] != volume) hChn[i].ChnVol = volume;
        h->ChnlPan[i] = p[64 + i];
        h->ChnlVol[i] = volume;
    }
    if (level || !IT_Transport) Song.GlobalVolume = h->GlobalVol;
    if (DriverSetMixVolume) DriverSetMixVolume(h->MixVolume);
    remute = true;
}
void it_set_orders(const uint8_t *p) { memcpy(Song.Orders, p, MAX_ORDERS); }
void it_set_macros(const uint8_t *p, uint32_t size) {
    if (size == (9 + 16 + 128) * 32) memcpy(Music_GetMIDIDataArea(), p, size);
    else Music_SetDefaultMIDIDataArea();
}
void it_set_pattern(uint8_t index, uint16_t rows, uint8_t *data) {
    if (index >= MAX_PATTERNS) return;
    Song.Patt[index] = (pattern_t){ rows, data };
    if (index == Song.CurrentPattern) {
        Song.DecodeExpectedPattern = 0xFFFE; // find our place in it again
        if (Song.CurrentRow < rows && Song.ProcessRow == Song.CurrentRow) Song.NumberOfRows = rows;
    }
}
static void silence(unsigned index) {
    for (unsigned i = 0; i < MAX_SLAVE_CHANNELS; i++) {
        slaveChn_t *s = &sChn[i];
        if (!(s->Flags & SF_CHAN_ON) || s->Smp != index) continue;
        s->Flags = SF_NOTE_STOP;
        if (!(s->HostChnNum & CHN_DISOWNED) && s->HostChnPtr)
            ((hostChn_t *)s->HostChnPtr)->Flags &= ~HF_CHAN_ON;
    }
}
// A null `data` changes only the header, so held notes pick up new loops.
void it_set_sample(uint8_t index, const uint8_t *p, uint8_t *data) {
    if (index >= 100) return;
    sample_t *s = &Song.Smp[index];
    if (data) {
        silence(index);
        s->OrigData = s->OrigDataR = s->DataR = NULL;
        s->Data = data + SMP_DAT_OFFSET;
    }
    bool valid = s->Data && (p[18] & 1);
    s->GlobVol = p[17];
    s->Flags = (p[18] & 0xF3) | (valid ? 1 : 0);
    if (!valid) { silence(index); s->Flags &= ~1; }
    s->Vol = p[19] > 64 ? 64 : p[19]; s->Cvt = 1; s->DefPan = p[47];
    s->Length = valid ? get32(p + 48) : 0;
    s->LoopBegin = get32(p + 52); s->LoopEnd = get32(p + 56);
    s->C5Speed = get32(p + 60);
    s->SustainLoopBegin = get32(p + 64); s->SustainLoopEnd = get32(p + 68);
    s->AutoVibratoSpeed = p[76]; s->AutoVibratoDepth = p[77];
    s->AutoVibratoRate = p[78]; s->AutoVibratoWaveform = p[79] & 3;
    Song.Header.SmpNum = 100;
    if (DriverFixSamples) DriverFixSamples();
    for (unsigned i = 0; valid && i < Driver.NumChannels; i++)
        if ((sChn[i].Flags & SF_CHAN_ON) && sChn[i].Smp == index && sChn[i].SmpPtr)
            GetLoopInformation(&sChn[i]);
}
void it_set_instrument(uint8_t index, const uint8_t *p) {
    if (index >= MAX_INSTRUMENTS) return;
    instrument_t *v = &Song.Ins[index];
    v->NNA = p[0x11] & 3; v->DCT = p[0x12]; v->DCA = p[0x13];
    v->FadeOut = get16(p + 0x14);
    v->PitchPanSep = p[0x16]; v->PitchPanCenter = p[0x17];
    v->GlobVol = p[0x18]; v->DefPan = p[0x19];
    v->RandVol = p[0x1A]; v->RandPan = p[0x1B];
    v->FilterCutoff = p[0x3A]; v->FilterResonance = p[0x3B];
    v->MIDIChn = p[0x3C]; v->MIDIProg = p[0x3D]; v->MIDIBank = get16(p + 0x3E);
    for (unsigned i = 0; i < 120; i++) v->SmpNoteTable[i] = get16(p + 0x40 + i * 2);
    env_t *env[] = { &v->VolEnv, &v->PanEnv, &v->PitchEnv };
    for (unsigned k = 0; k < 3; k++) {
        const uint8_t *e = p + 0x130 + 82 * k;
        env[k]->Flags = e[0];
        env[k]->Num = e[1] > 25 ? 25 : e[1];
        env[k]->LoopBegin = e[2]; env[k]->LoopEnd = e[3];
        env[k]->SustainLoopBegin = e[4]; env[k]->SustainLoopEnd = e[5];
        for (unsigned i = 0; i < 25; i++) {
            env[k]->NodePoints[i].Magnitude = (int8_t)e[6 + i * 3];
            env[k]->NodePoints[i].Tick = get16(e + 7 + i * 3);
        }
    }
}

bool it_start(uint8_t *data, uint32_t size, uint32_t rate) {
    if (!Music_Init(rate, 512, DRIVER_SB16MMX) ||
        Music_LoadFromData(data, size) != LOAD_OK || !Song.Loaded) return false;
    // MIDI notes point at this entry. They reach MIDI out instead of the mixer.
    static uint8_t silent[2 * SAMPLE_PAD_LENGTH + 2];
    Song.Smp[100] = (sample_t){ .GlobVol = 64, .Flags = 1, .Vol = 64, .Length = 1,
                                .C5Speed = 8363, .Data = silent + SMP_DAT_OFFSET };
    beat = data[30] ? data[30] : 4;
    it_play(0, 0, 0, 0, 0);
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

typedef struct { uint8_t sample, note, volume, pan; } Channel;
typedef struct {
    uint16_t order, pattern, row, speed, tempo, voices, ticks_left, tick_phase;
    uint16_t mode, serial, global, instruments[64];
    uint16_t unused;
    Channel channel[64];
} Status;
_Static_assert(sizeof(Status) == 408, "Rust Status ABI");

void it_render(int16_t *out, int32_t frames, uint64_t mask, Status *state) {
    static uint64_t previous;
    if (remute || mask != previous) {
        mute(mask);
        previous = mask;
        remute = false;
    }
    Music_FillAudioBuffer(out, frames);
    *state = (Status){ .order = Song.CurrentOrder, .pattern = Song.CurrentPattern,
                       .row = Song.CurrentRow, .speed = Song.CurrentSpeed,
                       .tempo = Song.Tempo, .ticks_left = Song.CurrentTick,
                       .tick_phase = SB16MMX_TickPhase(), .mode = IT_Transport,
                       .serial = serial, .global = Song.GlobalVolume };
    for (unsigned i = 0; i < Driver.NumChannels; i++) {
        slaveChn_t *s = &sChn[i];
        if (!(s->Flags & SF_CHAN_ON) || (s->Flags & SF_NOTE_STOP)) continue;
        state->voices++;
        Channel *c = &state->channel[s->HostChnNum & 63];
        uint8_t volume = (s->Flags & SF_CHN_MUTED) ? 0 : s->FinalVol128;
        if (!c->sample || volume > c->volume) {
            *c = (Channel){s->Smp + 1, s->Note, volume, s->FinalPan};
            state->instruments[s->HostChnNum & 63] = s->Ins == 255 ? 0 : s->Ins;
        }
    }
}
