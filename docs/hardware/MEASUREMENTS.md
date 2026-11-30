# Mechanical reference — millimetres
Actual stack bottom to top: Pi 5, active heatsink/fan, PiMIDI, Raspiaudio audio HAT. Audio and MIDI face the same long side as USB-C and two micro-HDMI ports. Ethernet and four USB-A ports are on the right short side as seen from the front. Photos are authoritative for orientation.

| ID | Owner measurement | Value (mm) |
|---|---|---:|
| A | Pi PCB underside to highest audio connector | 62 |
| B | Pi PCB top to PiMIDI PCB underside | 25 |
| C | Pi PCB top to audio PCB underside | 35 |
| D | Horizontal audio jack centre pitch | 15 |
| E | Vertical audio jack centre pitch | 14 |
| F | Audio jack coloured ring outside diameter | 8 |
| G | MIDI jack outside diameter | 5 |
| H | Pi left PCB edge to first audio jack centre | 12 |
| I | Horizontal MIDI jack centre pitch | 15 |
| J | Pi PCB underside to green jack centre | 54 |
| K | Pi PCB underside to pink jack centre | 42 |
| L | Pi PCB underside to MIDI jack centre | 28 |
| — | Connector protrusion (reported relative to front of Pi) | 3 |

IMPORTANT: E=14 contradicts J−K=12. Do not silently resolve. Confirm vertical pitch with owner or use separate provisional variables; latest J/K are suitable for a concept only. K−L=14. The MIDI first-jack horizontal offset has not been explicitly measured; do not assume H applies to MIDI. Confirm whether both types protrude 3 mm and exactly from which plane. Nominal Pi PCB 85×56; verify mounting holes and connector clearances against official mechanical drawings or actual board. PCB thickness, precise power/HDMI and right-side USB/Ethernet openings, power button, microSD access, LEDs, cooler clearance and all plug body diameters remain to measure. Do not assume audio or MIDI labels/order from artistic renders.

Proposed exterior 96 W × 66 D × 77 H, 2.5 walls, 3 base and top, 4.5 clearance under Pi PCB and above top of hardware, black ASA, removable panels, M2.5 mounting, vent slots near cooler, optional rubber feet. Front face may need local recesses or shared cutout for metal audio blocks to ensure full plug insertion; 3 mm protrusion alone does not establish a fit. Proposed exterior is not a verified fit. Design for horizontal airflow across heatsink with HAT stack in place. Keep GPIO pins away from fasteners and enclosure.

## Assets
- photos/front.jpg, left.jpg, rear.jpg, right.jpg: original owner photographs, named by orientation.
- renders/concept-v1.png: first AI render, MIDI row too low.
- renders/concept-v2.png: preferred corrected visual style, still not scale-accurate. Both incorrectly suggest Ethernet/USB on the rear and omit front USB-C/HDMI in main view; LEDs and branding are illustrative. No CAD/STL has been produced.
