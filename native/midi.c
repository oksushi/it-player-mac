// One virtual CoreMIDI port in each direction, plus any connected keyboards.
#include <CoreMIDI/CoreMIDI.h>
#include <stdbool.h>
#include <mach/mach_time.h>
#include <stdatomic.h>

extern void tracker_midi_in(const uint8_t *bytes, size_t length);

static MIDIClientRef client;
static MIDIEndpointRef source, expressive, destination;
static MIDIPortRef input;
static atomic_bool listening;

static void received(const MIDIPacketList *list, void *context, void *connection) {
    (void)context; (void)connection;
    if (!atomic_load(&listening)) return;
    const MIDIPacket *p = &list->packet[0];
    for (UInt32 i = 0; i < list->numPackets; i++) {
        tracker_midi_in(p->data, p->length);
        p = MIDIPacketNext(p);
    }
}
static void connect_inputs(void) {
    // Connecting the same source twice has no further effect.
    for (ItemCount i = 0; i < MIDIGetNumberOfSources(); i++) {
        MIDIEndpointRef e = MIDIGetSource(i);
        if (e != source && e != expressive) MIDIPortConnectSource(input, e, NULL);
    }
}
static void changed(const MIDINotification *message, void *context) {
    (void)context;
    if (message->messageID == kMIDIMsgSetupChanged) connect_inputs();
}
bool midi_open(void) {
    if (client) return true;
    if (MIDIClientCreate(CFSTR("IT Player for Mac"), changed, NULL, &client)) return false;
    if (MIDISourceCreate(client, CFSTR("Impulse Tracker"), &source) ||
        MIDIDestinationCreate(client, CFSTR("Impulse Tracker"), received, NULL, &destination) ||
        MIDIInputPortCreate(client, CFSTR("Keyboards"), received, NULL, &input)) {
        MIDIClientDispose(client);
        client = 0;
        return false;
    }
    connect_inputs();
    return true;
}
// A second source for MPE, which needs the channels of a port to itself.
bool midi_open_mpe(void) {
    if (!client) return false;
    return expressive || !MIDISourceCreate(client, CFSTR("Impulse Tracker MPE"), &expressive);
}
void midi_listen(bool on) { atomic_store(&listening, on); }
// `nanos` is on the uptime clock. Zero sends at once.
void midi_send(bool mpe, const uint8_t *bytes, size_t length, uint64_t nanos) {
    MIDIEndpointRef from = mpe ? expressive : source;
    if (!from) return;
    static mach_timebase_info_data_t base;
    if (!base.denom) mach_timebase_info(&base);
    MIDIPacketList list;
    MIDIPacket *p = MIDIPacketListInit(&list);
    MIDITimeStamp time = nanos ? (MIDITimeStamp)((__uint128_t)nanos * base.denom / base.numer)
                               : mach_absolute_time();
    if (MIDIPacketListAdd(&list, sizeof list, p, time, length, bytes)) MIDIReceived(from, &list);
}
