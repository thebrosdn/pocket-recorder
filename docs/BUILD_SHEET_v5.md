# PocketRecorder v5: build sheet

Board: 36 x 66 mm, 2 layers, 1.6 mm. Everything is hand-soldered. **Not built or tested yet.**

## Before you order
1. Print `fit_check_1to1_v5.pdf` at 100% and lay the real mic, screen, XIAO and battery on it.
2. Check the screen's pin order. The board expects GND, VCC, SCL, SDA. If yours is VCC, GND, SCL, SDA, cut the thin link between pads 1-2 on JP1 **and** JP2, then bridge pads 2-3 on both. Do this before fitting the screen, because the jumpers are underneath it.
3. Order `pocket_rec_v5_gerbers.zip`: 2 layers, 1.6 mm, any colour.

## Parts
| Ref | Part | Notes |
|---|---|---|
| U2 | XIAO ESP32S3 Sense, with its clip-on Wi-Fi antenna | Camera removed |
| J1 | Adafruit MAX9814 mic module | Same one as v4 |
| J2 | 0.96" SSD1306 OLED, I2C, 4 pins, about 27.3 x 27.8 mm | See pin order above |
| U1 | TP4056 charger chip, SOP-8 with metal pad underneath (ESOP-8) | The fiddliest joint |
| C1, C2 | 10 uF 1206, 16 V or higher | |
| C3 / C4 | 100 nF / 10 nF 1206 | |
| R1 | 10k 1206 | Always fit |
| R2 | 4.7k 1206 | **Only with a cell rated for 1C (500 mA) charging** |
| R3 | 1M 1206 | Battery reading |
| R4 | 220k 1206 | Battery reading |
| R6 | 120k 1206 | Charger sensing |
| D1 | 1N4148W diode, SOD-123 | Charger sensing. The stripe goes toward the right edge of the board |
| R5 | 1k 1206 | Mic filter |
| SW1, SW2 | 6 x 6 mm through-hole buttons | Same as v4 |
| Cell | 500 mAh protected LiPo (503035), up to 29 x 35.8 x 5 mm | Check its datasheet for max charge current |

## Pin map (firmware must change to match)
| XIAO pin | GPIO | Use | v4 (after rework) |
|---|---|---|---|
| D0 | 1 | REC button | same |
| D1 | 2 | PWR button | same |
| D2 | 3 | Battery voltage (x 0.18), and above 2.5 V when USB power is present | mic ground |
| D3 | 4 | Mic audio | mic power |
| D4 | 5 | Screen SDA | mic gain |
| D5 | 6 | Screen SCL | mic audio |
| D6 | 43 | Mic power: high = on | unused |
| D7 | 44 | Mic gain: floating 60 dB, low 50, high 40 | LED |
| D8-D10, GPIO21 | 7, 8, 9, 21 | microSD, on the Sense board | same |

**Do not run the v4 firmware on this board.** It has no screen support and reads the mic from the wrong pin. The mic's AR pin is left unconnected on purpose.

## Charging
Plugging in, to a computer or a wall charger, also wakes the recorder so it can start syncing. D1 and R6 do that.

The new charger works alongside the XIAO's own (about 110 mA by its schematic).

| Fitted | Total current | 500 mAh from empty (estimate) |
|---|---|---|
| R1 only | about 240 mA | about 2.5 h |
| R1 + R2 | about 485 mA | about 1.5 h |

500 mAh cells differ: one 503035 datasheet allows 250 mA at most, another allows 500 mA. If you can't find the figure for yours, leave R2 off.

## Solder order
1. U1 first: line up pin 1 with the white mark at top left. Tack one corner, check it, then do the rest. Heat the metal pad from the back through the small holes with plenty of flux.
2. C1, C2, R1 (and R2 if allowed), then R3, R4, C3, R5, C4, and R6 and D1 to the right of the screen.
3. OLED jumpers, if they need swapping.
4. XIAO: solder short bare wires to its BAT+ and BAT- pads first. **Check the labels on the XIAO itself**: BAT+ goes through hole B+, BAT- through B-. Then fit the XIAO on pins, or flat using the side pads.
5. Mic, with the capsule facing you. The board label and mic label must match at every pin.
6. Trim every pin on the back flush and cover them with Kapton tape. The battery sits right next to them.
7. Buttons, then the screen.
8. Test on USB with no battery. With the meter, 5V to GND and 3V3 to GND must not beep before you plug in. The D2 pin should read above 2.5 V while plugged in.
9. Cell last: feed its wires through the two plain holes, then solder + and - at CELL. The holes take the strain off the joints. Now unplug USB: D2 must drop below 0.8 V. If it doesn't, check D1's direction and the R3, R4 and R6 values.
10. Clip on the Wi-Fi antenna and stick it to the inside of the plastic case, away from the battery.
