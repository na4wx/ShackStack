# ADRL (Adaptive Digital Radio Line): specification 0.3

A chat and file network for amateur radio: one station hosts, others join, and they send text, bulletins,
files and pictures to each other through an ordinary transceiver's audio. This document describes everything
sent on the air, so that anyone can receive it or write their own software. Nothing is encrypted or obscured.

Implemented in [modules/modes/adrl](../modules/modes/adrl). **Tested only against simulations, never on the
air.** The reasons behind the design are in [adrl.md](adrl.md). Message format version: 1.

Numbers are sent most significant byte first. Bit 0 is the least significant.

## 1. The signal

OFDM in the radio's audio passband: upper sideband on HF, FM on VHF and UHF.

| | |
|---|---|
| Sample rate used in this description | 12,000 Hz |
| Symbol body | 384 samples (32 ms); tone *k* is at 31.25 × *k* Hz |
| Cyclic prefix | 60 samples (5 ms); a symbol is 444 samples (37 ms) |
| Symbol edges | raised-cosine fade over 24 samples, overlapping the neighbouring symbol |
| Narrow tone set (HF) | tones 10 to 87: 312.5 to 2718.75 Hz, about 2.4 kHz occupied |
| Wide tone set (FM) | tones 10 to 127: 312.5 to 3968.75 Hz |
| Pilot tones | tone *k* when (*k* − 10) is divisible by 3; known values, no data |
| Peaks | clipped at 2.2 times the symbol's RMS, keeping only the tones in use |
| Filter | band-pass from 90 Hz below the lowest tone to 90 Hz above the highest |

### Known values and the random sequence

Wherever this document says *sequence(seed)* it means 32-bit xorshift: the state starts as `seed | 1`; each
word is produced by `x ^= x << 13; x ^= x >> 17; x ^= x << 5`. A *bit* of the sequence is bit 7 of a word.

*known(kind, symbol)* is one value per tone, from sequence(`9E3779B9 ^ (kind << 16) ^ symbol`): for tone 0,
1, 2 and so on in order, +1 for a bit of 0 and −1 for a bit of 1.

### A burst

1. **Finding symbol:** the even tones from 10 to 86, value known(1, 0) × √2. Sent as a 60-sample prefix and
   then the 384-sample body twice, so it repeats every 192 samples.
2. **Measuring symbol:** tones 10 to 86, value known(2, 0).
3. **PHY header**, narrow tones, level 0.
4. **Control segment**, narrow tones, level 0.
5. **Data blocks**, if any, at the level and tones named in the header.

Each of 3 to 5 starts on a new symbol. Symbols after the preamble are numbered from 0 across all three, and
the pilots of symbol *n* carry known(3, *n*).

**PHY header** (16 bytes, then CRC-16/CCITT-FALSE):

| Field | Bytes |
|---|---|
| Always `02` | 1 |
| Data level, 1 to 8 | 1 |
| Control length, without its check (at most 600) | 2 |
| Number of data blocks (at most 300) | 2 |
| Length of each block, without its check (at most 200) | 2 |
| Tone mask for the data | 8 |

**Tone mask:** bit *b* (byte *b*/8, bit *b* mod 8) covers tones 10+2*b* and 11+2*b*.

**Control segment:** one message (section 2) followed by its CRC-32 (IEEE).

**Data blocks:** each padded with zeros to the stated length, followed by its own CRC-32, so that the blocks
that survive are kept when others are lost.

### Coding

The header, the control segment and each block is one *codeword*:

1. **Scramble:** XOR each byte with the low byte of successive words of sequence(`1ACFFC1D`), restarted for
   each codeword. This only evens out the signal.
2. **Protect** it with one of the two codes below.

All codewords of one segment are then joined and **interleaved**: take the list 0 to *n*−1; with
sequence(`53484E31 ^ n`), for *i* from *n*−1 down to 1, swap entries *i* and (word mod (*i*+1)). The bit sent
in position *j* is the coded bit at position `list[j]`.

The bits fill the segment's non-pilot tones from lowest to highest, then the next symbol. Spare places in the
last symbol are filled from sequence(`0B5E55ED`), restarted for each segment.

**Level 0, the header and control:** a convolutional code, constraint length 7, rate 1/2, generators 133 and 171 (octal). Bits go in most
significant first, followed by six zeros. The register is `(new bit << 6) | state`; the two outputs are the
parity of the register masked with each generator; the next state is the register shifted right by one. The
whole coded codeword is sent three times in a row.

**Levels 1 to 8, data blocks:** a low-density parity-check code of the repeat-accumulate kind. The *k* data
bits, most significant first, are sent as they are, followed by *m* parity bits. Parity bit *j* is parity bit
*j*−1 (0 for the first) XOR every data bit that check *j* covers.

| Rate | Checks *m* | Data bits covered by 8 checks |
|---|---|---|
| 1/2 | *k* | those whose number is divisible by 4 |
| 2/3 | *k*/2, rounded up | by 5 |
| 3/4 | *k*/3, rounded up | by 6 |

All other data bits are covered by 3 checks. Which ones is found by this recipe, the same for sender and
receiver:

1. *most* = the total number of coverings divided by *m*, rounded up. Start
   sequence(`4144524C ^ (m << 16) ^ k`), kept to 32 bits.
2. For each data bit in order, choose its checks one at a time: draw *c* = word mod *m*, counting draws from 1
   for each choice, until one is accepted.
3. Reject *c* if the bit already has it. Reject it if check *c* already covers *most* bits, during the first
   800 draws. Reject it, during the first 400 draws, if for any check *d* the bit already has, *c* and *d* are
   the same or neighbours, or some bit (this one or an earlier one) already has both.

The code is linear, so any soft decoder works; ShackStack uses min-sum, scaled by 0.8, for up to 40 rounds.

### Levels

| Level | Modulation | Code | Narrow, bit/s | Use |
|---|---|---|---|---|
| 0 | BPSK | 1/2, sent 3 times | about 220 | header and control |
| 1 | BPSK | 1/2 | 659 | data |
| 2 | QPSK | 1/2 | 1,273 | data |
| 3 | QPSK | 3/4 | 1,846 | data |
| 4 | 16QAM | 1/2 | 2,385 | data |
| 5 | 16QAM | 2/3 | 3,047 | data |
| 6 | 16QAM | 3/4 | 3,358 | data |
| 7 | 64QAM | 2/3 | 4,234 | data |
| 8 | 64QAM | 3/4 | 4,631 | data |

Constellations are Gray coded, the first half of a tone's bits (most significant first) on the real axis and
the second half on the imaginary. Amplitudes for bit values 0, 1, 2 …: one bit `+1, −1`; two bits
`3, 1, −3, −1`; three bits `7, 5, 1, 3, −7, −5, −1, −3`. BPSK uses the real axis only. QPSK, 16QAM and 64QAM
are scaled by 1/√2, 1/√10 and 1/√42.

## 2. Messages

### Callsigns

3 to 12 letters, digits, `/` or `-`, with at least one of each of the first two.

- **Short** (up to 6 characters of space, 0-9, A-Z): a 32-bit number, base 37, space = 0, first character most
  significant, padded on the right with spaces.
- **Long**: the 32 bits `FFFFFFFF`, then a 64-bit number, base 40, the same way (`/` = 37, `-` = 38).
- An **empty** callsign (value 0) means everyone.

### Common header

| Field | Bytes | Content |
|---|---|---|
| Version and type | 1 | high 4 bits: 1; low 4 bits: type |
| Flags | 1 | bit 0: passed on for another station; bit 1: repeater net |
| Net ID | 2 | 0 when not yet in a net |
| Source | 1 | address of the station transmitting |
| Destination | 1 | address, 0 (a station with none) or 255 (everyone) |
| Callsign | 4 or 12 | **of the station transmitting** |
| Origin, if flag bit 0 | 1 + 4 or 12 | address and callsign of the station the message is from |

Every transmission carries the transmitting station's callsign, which is its identification.

**Addresses:** 1 to 16 are members, the host among them; 0 is not yet joined; 255 is everyone. A message with
any other source, origin or given address is ignored, as is one with another version, another repeater flag,
or too few bytes. Extra bytes at the end are ignored.

### Types

| Type | Name | Body after the header |
|---|---|---|
| 0 | CALL | willing to host (1) |
| 1 | HEARTBEAT | members (2), sponsored (2), successors (3), listed (2), one callsign for each listed bit, then author (callsign) and number (2) of the latest message to everyone that the host has whole; an empty callsign when there is none |
| 2 | NET | how well the CALL was heard, dB (1, signed); flags (1): 1 hears the host, 2 can be go-between |
| 3 | JOIN | willing to host (1) |
| 4 | WELCOME | newcomer's callsign, address given (1), level (1) |
| 5 | FULL | newcomer's callsign |
| 6 | REQUEST | bytes waiting (4) |
| 7 | GRANT | address that may send (1), seconds (1) |
| 8 | DATA | author, addressee (callsigns), message number (2), total blocks (2), blocks still to come in later transfers (2); blocks follow as data |
| 9 | ACK | author, number (2), stage (1), tone mask (8), level (1), base (2), length (1), bitmap |
| 10 | REPORT | stations heard (2), stations missed (2), willing to host (1), then 4 bits of level for each station heard, in address order, the first in the high half of a byte |
| 11 | CHECK | none |
| 12 | HEARD | seconds since the host was heard (1) |
| 13 | LEAVE | successor's address (1), net to join instead (2) |
| 14 | NEED | author, number (2), tone mask (8), level (1), base (2), length (1), bitmap |

In the 16-bit station sets, bit *n* stands for address *n*+1.

**DATA blocks:** block index (2), then up to 128 bytes of the message.

**ACK:** stage 0 partial, 1 held by a relaying station, 2 delivered, 3 could not be delivered. All blocks
before *base* have arrived; bit *i* of the bitmap (at most 25 bytes) says block *base*+*i* has. The tone mask
names the tones that arrived well in the transfer.

**NEED** asks its destination for the missing blocks of a message to everyone, described as in an ACK. An
empty bitmap asks for every block from *base*. Blocks beyond the bitmap count as missing.

**Level**, wherever it appears, is the fastest level that station should be able to copy from the other one,
as section 5 finds it; 0 means it is not known.

### What a message contains

Kind (1: 0 text, 1 bulletin, 2 text file, 3 image, 4 other file), flags (1: bit 0 compressed), size before
compression (4), first 8 bytes of the SHA-256 of the content, name length (1), name in UTF-8, stored length
(4), stored bytes. Compression is raw DEFLATE (RFC 1951), used only when it makes the content smaller. The
whole is cut into blocks of 128 bytes. Content is at most 32 KB.

A receiver must not trust the name or the size: remove any path and control characters from the name, limit it
to 64 bytes, and never decompress beyond the stated size.

## 3. The net

Times are in seconds. A station does nothing until its operator switches the net on.

### Finding or starting a net

1. Listen 10 to 14. A HEARTBEAT: join (section below).
2. Send CALL; wait 18 to 22. Three calls in all.
3. If only NET answers came, join through the best-heard member that hears the host and can be go-between.
4. Otherwise, if willing to host, and at least 75 have passed since looking began and since any net was heard:
   become host with a random non-zero net ID and address 1. If a net was heard more recently, call again.
5. If not willing, or turned away as full: listen only, and look again after 300. A station turned away does
   not ask again on hearing a heartbeat.

A host answers CALL with a HEARTBEAT after 0.8 to 3 (not if one went in the last 10). A member that is not
itself behind a go-between answers NET after 6 to 14, unless a usable NET answer or a JOIN is heard first. A
station still looking that hears a CALL waits longer before its own.

### Joining

Send JOIN to the host, or to the go-between. Retry every 14 (21 through a go-between), three times, then look
again. The host answers WELCOME with an address (a returning callsign keeps its old one) or FULL.

### Heartbeat

The host sends one every 54 to 60, on the air at most 5 seconds. When the callsigns do not all fit, *listed*
says which are included, and the rest follow in later heartbeats. The host drops a member unheard for 15
minutes. A member whose address is no longer listed, or carries another callsign, joins again.

### Go-between

One hop only. The go-between passes on the newcomer's JOIN, requests, reports and marks to the host, and the
heartbeat, grants and answers to the newcomer, each with flag bit 0 and the origin. A newcomer that starts
hearing the host itself joins again directly.

### Taking over from a silent host

The host names up to three successors, from willing members that are not behind a go-between, those hearing
most members first.

1. The first successor acts after 135 without a heartbeat (two missed), the second after 155, the third after
   175.
2. It sends CHECK (after 0 to 4) and waits 14. Any member that heard the host within 75 answers HEARD after 1
   to 6.
3. With no answer, it asks once more; with none again, it becomes host, keeping the net ID and addresses.
4. A member that hears a new host while it still hears the old one says HEARD to the new one, which gives up
   and looks for the net again.
5. A member that has heard no host for 255 looks again.

A host switching off sends LEAVE with its successor, who takes over at once.

### Two hosts

A host that hears another host's heartbeat: in different nets, the one with fewer members gives way (equal:
the higher net ID), sends LEAVE naming the other net, and joins it; its members follow. In the same net, the
one with the higher address and callsign gives way and joins again. The one that stays answers with a
heartbeat after 1 to 9.

## 4. Sending

### Turns

- After each heartbeat and each transfer comes a **request window**: four slots of 2.2, starting 0.3 after. A
  member with something to send picks one at random. With the channel idle for 5, it may ask at any time
  after a further 0 to 3. It asks again no sooner than 25.
- REQUEST's byte count is at most 512 for short messages and at least 2048 for others. The host grants those
  of 1024 or less first, then in order of asking; its own messages take their turn the same way.
- GRANT names one station for 20 seconds (HF) or 30 (FM). That station sends one DATA transfer within it.
  Everyone else stays quiet; only delivery marks, LEAVE and grants passed on by a go-between may go.
- **Short messages go without asking.** When everything left of a message fits a transfer of 3.5 or less, and
  it has not been tried that way before, a member not behind a go-between sends the DATA itself where it would
  have sent REQUEST. It may collide, so the host answers one to everyone with an ACK: *held* when whole, or
  *partial*. Without an answer the sender goes on with REQUEST.
- Before transmitting, a station listens; if the channel is busy it waits and tries 0.3 to 1.5 later.

### Is the channel in use?

Any one of these counts, for 3 seconds after it was last seen, unless the sound was one of the net's own bursts:

- a part of the spectrum 94 Hz wide holds more than 4 times the power of the middle one (the median) of its neighbours, 8 on each
  side, over half a second: a carrier, Morse, teletype, voice;
- the sound has more than 6.3 times (8 dB) its usual power, which is the quietest tenth of the last ten
  minutes;
- the radio's S-meter is about two S-units above its own usual reading, twice in a row.

This is ShackStack's test; other software may use another, but loudness alone is not enough, because a radio's
automatic gain can make a steady signal as quiet as noise.

### Delivery

- The addressee of a transfer answers ACK 0.5 after it ends. The sender sends only what is missing.
- With no mark within 10, the sender tries again. It gives up after 4 turns without progress, or 20 minutes
  without any.
- A message to everyone is sent once and not acknowledged, except as above. One that stays incomplete for 5
  minutes is shown as incomplete until the rest arrives.

### Filling in a message to everyone

- A station missing blocks sends NEED to the station that last sent them, in the request window after the last
  transfer of the message, or 60 after hearing the last of it. It asks again every 60, up to 5 times without
  getting any of it, from the third time asking the host.
- A station that hears a NEED covering all that it misses itself does not ask, and waits another 60.
- Whoever is asked sends the missing blocks to everyone again, as another transfer with its own turn, one
  level slower for each time it has done so (at most three). It keeps messages for 10 minutes for this and
  sends one again at most 10 times. The host also answers for messages it only received.
- A station that has none of the message named in the HEARTBEAT, and did not hear it named in the first
  HEARTBEAT after joining, asks the host for all of it.

### Relaying

Members report which stations they hear, when that changes and at least every 5 minutes, and which granted
stations they did not hear.

- **To one station:** the host (or go-between) notes a transfer to another station. If that station's mark is
  not heard within 4.5 and the relay has the whole message, it answers *held* and delivers it itself, then
  reports *delivered* or *failed* to the author. It answers *partial* for an addressee only if that addressee
  has never answered.
- **To everyone:** the host repeats the message when a member does not report hearing the author, and repeats
  recent messages (up to 10 minutes) from stations a member reports having missed. A go-between repeats it for
  those behind it.
- A message keeps its author and number, so copies are recognized.

## 5. Speed

- Header and control always use level 0.
- Each station finds the level it can copy from the signal quality it measures on what the other sends: level 2
  from 7 dB, 3 from 11, 4 from 12.5, 5 from 15.5, 6 from 17, 7 from 20, 8 from 21.5. It tells the other in
  ACK, NEED, REPORT and WELCOME (not in one passed on by a go-between, which has another path).
- The starting level to a station is the one it last told us; until then, the one we find for it.
- After a transfer with nothing lost, one step up (at most three above that start); with more than a quarter
  lost, one down; with no mark at all, two down and the tone report is forgotten.
- A sender uses only tones that are in the receiver's last tone mask and in the set for the band. With fewer
  than 16 data tones left, it uses the narrow set.
- To everyone: one step below the slowest member's level, and only tones all members can use.

## 6. Repeaters

The operator marks the net as on a repeater, and every message sets flag bit 1. Then nothing is relayed and
there are no go-betweens; each transmission starts with 0.5 of silence while the repeater keys up, and follows
2 of quiet. A transfer is at most 30, well inside usual repeater time-outs.

## 7. Listening only

A station may follow a net without joining: it shows the members named in heartbeats and the messages to
everyone, and transmits nothing at all.

## 8. What software must do

- Transmit only while the operator has the net switched on; offer hosting and relaying as separate choices.
- Stop at once when told to, sending nothing more.
- Transmit only where the operator's license allows data, within the bandwidth allowed there.
- Run without an operator present only where automatic control of this bandwidth is allowed. ShackStack
  switches itself off elsewhere after 30 minutes without the operator touching it.
- Limit airtime (ShackStack: half of any five minutes) and listen before transmitting.
- Say that every message is public.

## 9. Limits of this version

- Never tried on the air. Speeds and timers come from simulation.
- United States rules only; lower sideband is not supported.
- A station can be at most one hop from the host.
- Two nets that cannot hear each other share a frequency without knowing.
- Whether a picture sent as a file counts as *data* or *image* emission under 47 CFR 97.3 is not settled.
