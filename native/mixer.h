#include <stdbool.h>
#include <stdint.h>
void lockMixer(void);
void unlockMixer(void);
bool openMixer(int32_t rate, int32_t frames);
void closeMixer(void);
