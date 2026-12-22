// Battery estimate without a battery sensor (the board can't read the cell
// voltage). Charge is counted in software: each state draws a typical current
// for as long as the recorder spends in it, and time plugged into a computer
// adds charge back. The running figure is kept in flash so it survives deep
// sleep and power loss. It drifts, so treat it as a rough guide.
#pragma once

#include <stdint.h>

namespace battery_est {

enum State : uint8_t { IDLE, RECORDING, CHARGING };

void begin();                 // restores the figure; counts the deep sleep just ended
void update(State s);         // call often from loop()
void beforeSleep();           // saves the figure and the time sleep starts
void setMeasured(int percent); // v5: replaces the count with a real reading
void markFull();              // e.g. after a long charge
float mahLeft();
int percent();
uint32_t recordMinutesLeft();
bool writeStatusFile();       // /STATUS.TXT for the desktop app

}  // namespace battery_est
