# Klangkern OS voor Raspberry Pi 5

Dit is de bouwconfiguratie voor een arm64-appliance op basis van Raspberry Pi OS Lite (Debian Trixie). De scripts maken een overlay voor een afzonderlijke rootfs. Ze installeren geen pakket op de bouwmachine en wijzigen geen live bootconfiguratie.

## Profielen

| Profiel | Inhoud |
| --- | --- |
| Basis | C++-engine, JACK/ALSA, Rust-API en gebouwde React-bestanden. |
| `--lan-web` | HTTP op poort 80 voor private IPv4-adressen, via de ingebouwde systemd-socketproxy. |
| `--native-vst3` | Native ARM64 VST3-scanner en DSP-worker, met Bubblewrap. |
| `--preview` | De native worker met X11-editorondersteuning, Xvfb en de optionele previewservice. |
| `--windows-vst3` | Native scanner, x64 Windows-worker, Wine WoW64, Box64 en private Wine-prefixen. Xvfb blijft nodig voor scans en de fallback van sommige plug-ins. Voeg `--preview` toe voor native editorbeelden in de webinterface. |

De lijsten in [packages](packages/) zijn aanvullingen op Lite. Installeer alleen de lijsten voor het gekozen profiel met `--no-install-recommends`. Windows gebruikt ook de Xvfb-pakketten uit `preview.txt`. De basis gebruikt geen desktop, Node.js, Python of compiler op het toestel. SSH of een reverse proxy is optioneel. Controleer de daadwerkelijk gelinkte runtimebibliotheken met `ldd` op de ARM64-rootfs. Laat de pakketbeheerder hun transitieve afhankelijkheden oplossen.

## 4 KiB-kernel en HATs

Gebruik de Raspberry Pi-kernel met `bcm2711_defconfig` voor de Pi 5. Die levert `kernel8.img` met 4 KiB-pagina’s. De standaard Pi 5-kernel `kernel_2712.img` gebruikt 16 KiB. Raspberry Pi documenteert beide paden. [Raspberry Pi-kerneldocumentatie](https://www.raspberrypi.com/documentation/computers/linux_kernel.html)

De referentie-Pi draaide op `6.18.65-v8+` met `getconf PAGESIZE` gelijk aan `4096`. [versions.env](versions.env) koppelt de broncommit aan de firmware-revisie van die Pi. Maak de bootbestanden met de bijbehorende modules en DTB’s in één stagingmap. Op een niet-ARM64 Linux-builder voer je dit uit:

```sh
. os/versions.env
git clone https://github.com/raspberrypi/linux.git pi-linux
git -C pi-linux checkout --detach "$PI_KERNEL_COMMIT"
CROSS_COMPILE=aarch64-linux-gnu- bash os/scripts/build-kernel.sh pi-linux kernel-out
```

Voor een image op basis van de distributiepakketten is `linux-image-rpi-v8` de kandidaat. Gebruik de bijbehorende firmware, DTB’s en modules uit dezelfde pakketset. Combineer geen modules van de distro-kernel met een bronbuild. Laat de vorige bootbestanden beschikbaar en bewaar een kopie van `config.txt`. Voeg alleen op het testmedium `include klangkern-4k.conf` toe. Controleer na de boot `uname -r` en `getconf PAGESIZE`.

Voor de **Raspiaudio 8xIN+8xOUT** staat de door de leverancier voorgeschreven `hifiberry-dac8x`-overlay apart. Gebruik hem alleen als de overeenkomstige `.dtbo` bij de geselecteerde kernel aanwezig is. Die combinatie was zichtbaar via ALSA op de referentie-Pi. [Raspiaudio installatiehandleiding](https://forum.raspiaudio.com/t/8xout-8xin-out-for-raspberry-pi5-installation-guide/1273)

Voor **PiMIDI** moet de Blokas-driver beschikbaar zijn voor de precieze kernel op het image. Installeer de bijbehorende module en overlay volgens de leverancier en controleer de fysieke selector vóór je `pimidi.conf.example` overneemt. De bestaande Pi gebruikt selector 2. Herhaal `amidi -l` en de 8×8-ALSA-test na iedere kernelwissel. [Blokas installatie](https://blokas.io/pimidi/docs/) · [Blokas overlayconfiguratie](https://blokas.io/pimidi/docs/advanced-configuration/)

## Wine en Box64

De kandidaat voor het nieuwe image is **Wine 11.23 WoW64 (amd64)** met **Box64-tag `v0.4.5-2`**. Wine 11.23 is een ontwikkelrelease. GitHub markeert `v0.4.4` als de laatste formele Box64-release. De kandidaat gebruikt een nieuwere, op commit vastgezette upstreamtag. De bestaande compatibiliteitsreferentie is Wine 11.16 met Box64 `v0.4.5-1` op 4 KiB. Houd die runtime en zijn Wine-prefixen apart als terugvaloptie tot de kandidaat op de Pi is gevalideerd. [WineHQ 11.23](https://www.winehq.org/news/2026112701) · [Box64-release](https://github.com/ptitSeb/box64/releases/tag/v0.4.4) · [Box64-tag](https://github.com/ptitSeb/box64/tree/v0.4.5-2)

Download het draagbare WoW64-archief van de gelinkte release. De builder controleert de gepubliceerde SHA-256 en de Box64-broncommit. Hij bouwt Box64 voor de Pi 5 en neemt alleen de runtime plus drie guestbibliotheken over. Gebruik hiervoor een ARM64 Linux-builder met Git, CMake, een C-compiler, Python voor Box64’s buildgeneratie en tar met XZ-ondersteuning. [WoW64-archief en checksums](https://github.com/Kron4ek/Wine-Builds/releases/tag/11.23)

```sh
. os/versions.env
git clone https://github.com/ptitSeb/box64.git box64-src
git -C box64-src checkout --detach "$BOX64_COMMIT"
curl --fail --location --remote-name \
  "https://github.com/Kron4ek/Wine-Builds/releases/download/$WINE_VERSION/$WINE_ARCHIVE"
bash os/scripts/build-compat.sh box64-src "$WINE_ARCHIVE" compat-out
```

Plaats `compat-out/compat` in de artifactmap. Voor de Windows-worker bouw je de MinGW-binary met de VST3 SDK-tag uit `versions.env` en statische Protobuf 3.21.12, inclusief matching gegenereerde C++-bindings. Zie [Windows VST3-bouwinstructies](../docs/hardware/WINDOWS_VST_EXPERIMENT.md#requirements-for-a-klangkern-os-image). De appliance gebruikt expliciete Box64-aanroepen vanuit de bestaande wrapper. Een globale binfmt-handler, i386-pakketarch, WineHQ-systeeminstallatie, Proton en Box86 zijn voor dit profiel niet nodig.

Maak voor elke Wine-versie eerst één schoon, 64-bits prefix in een geïsoleerde testomgeving. Stop Wine en laat de servicegebruiker er aparte prefixes van maken. Begin bijvoorbeeld met vier streamslots en voeg er pas toe als er meer Windows-effecten tegelijk nodig zijn:

```sh
sudo -u klangkern /opt/klangkern/scripts/init-wine-prefix.sh \
  /var/lib/klangkern/prefix-template
sudo -u klangkern /opt/klangkern/scripts/prepare-wine-prefixes.sh \
  /var/lib/klangkern/prefix-template 4
```

De helper bewaart bestaande prefixes en maakt één scan- en één editorprefix. Elke Windows-audioworker heeft een eigen streamslot nodig. Zet de Windows-schakelaar pas aan nadat de prefixen, 4 KiB-kernel en sandbox zijn gecontroleerd. De meegeleverde tmpfiles-config maakt de eerste instelling met Windows uitgeschakeld. Bij een upgrade van Wine maak je nieuwe prefixen voor de nieuwe versie, zodat terugrollen de vorige states behoudt.

## Applicatie en systemd

Bouw de native engine, Rust-API en webbuild volgens de [README](../README.md). De artifactmap bevat de uitvoerbare bestanden `klangkern`, `klangkern-api` en de inhoud van `web/dist` in een map `web/`. Voeg per profiel `klangkern-vst3-probe` en `klangkern-vst3-windows.exe` toe. Bouw de native probe met `-DKLANGKERN_VST3_EDITOR=ON` wanneer je preview gebruikt. De applicatiebinaries en webbestanden worden samen van één broncommit gebouwd.

```sh
bash os/scripts/stage.sh artifacts appliance-overlay
# Voor de volledige testvariant op een apart medium:
bash os/scripts/stage.sh artifacts appliance-preview-overlay --preview --windows-vst3
```

Integreer de overlay als root-owned bestanden in de aparte image-rootfs. Voer daar systemd-sysusers en tmpfiles uit en schakel `klangkern.service` in. De service draait als gebruiker `klangkern`, leest en schrijft uitsluitend zijn servicestate onder `/var/lib/klangkern` en houdt de engine-socket onder `/run/klangkern`. De API luistert op loopbackpoort 5080. Configureer na de eerste boot via Settings zelf de juiste kaart en routes. Het image zet geen fysieke aansluitingen of mutes open.

Bewaar de pakket- en bronversies per image. Neem de licentieteksten en toepasselijke bronverwijzingen mee bij distributie van de runtime. De repository bevat alleen configuratie en bouwscripts.

De Rust-API beheert JACK, de engine en de workerbroker. Een workerproces ontstaat pas wanneer een effect het nodig heeft. Er is dus geen systemd-service per VST3 en geen permanent draaiende Wine-host in het basisprofiel. `klangkern-preview.service` is de optionele tweede unit. Vul `/etc/klangkern/editors.tsv` vanuit het voorbeeld met echte bundelpaden en class-ID’s. De preview luistert op loopbackpoort 5081 en deelt de state en engine-socket van de audio-API. Gebruik voor browsertoegang tot beide API’s de optionele [loopbackproxy](config/preview.Caddyfile) en een SSH-tunnel naar poort 8080.

Voor rechtstreekse toegang tot de basisinterface op een vertrouwd LAN stage je met `--lan-web` en voer je `systemctl --root="$rootfs" enable klangkern-lan.socket` uit. Open `http://<IPv4-adres-van-de-Pi>/`. Alle toegelaten LAN-clients kunnen het rack bedienen. Gebruik dit profiel op een vertrouwd netwerk zonder port forwarding. De adresfilter vereist cgroup-BPF in de kernel.

## Vrijgavecontrole

1. Boot van het aparte medium en verifieer `aarch64`, `4096` en de actieve kernel/modules. Controleer ALSA 8×8 en PiMIDI met de geselecteerde drivers.
2. Controleer `systemctl status klangkern`, de API op loopback en dat fysieke uitgangen gedempt starten. Controleer in hetzelfde service-account dat Bubblewrap user namespaces kan maken.
3. Test een native VST3, de Windows-scan, DSP en preview met het optionele profiel. Sluit de editor, verwijder het effect en schakel Windows VST3 uit. Controleer dat de bijbehorende processen stoppen.
4. Meet XRUNs en geheugen met het doelrack. Noteer de image-, kernel-, Wine- en Box64-versies voordat je een combinatie als referentie vrijgeeft.
