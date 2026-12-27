"""Make sample-data/: a small practice set for the pretend pedal and the tests.

    python tools/make-sample-data.py

A real pedal needs the files of your own HX Edit, which tools/get-line6-data.py copies. Those
belong to Line 6 and are not part of this project. So that everything can be tried and tested
without them, this writes a few dozen models in the same format.

What is as on the pedal: the ids of those models, their short names, their numbers, the names and
the order of their knobs, and the names of the microphones and note lengths to choose from. The
pedal and preset files speak in these. Plain ranges, such as from 0 to 10 or off and on, are the
same as well. What is ours: the other ranges, the defaults, the layout of the values, and all
pictures, which are drawn below. This script reads none of HX Edit's files. As not every range is
right, the app never uses this set with a real pedal.
"""

import json
import struct
import zlib
from pathlib import Path

OUT = Path(__file__).resolve().parent.parent / "sample-data"
SIZE = 160  # of a picture, in pixels each way

# ---------- Knobs ----------

KNOB = "knob"
SYNC = "note_sync"
NOTES = ["1/1"] + [
    f"1/{part}{kind}" for part in (2, 4, 8, 16, 32, 64) for kind in (" Dotted", "", " Triplet")
]
GUITAR_MICS = [
    "57 Dynamic", "409 Dynamic", "421 Dynamic", "30 Dynamic", "906 Dynamic", "121 Ribbon",
    "160 Ribbon", "4038 Ribbon", "414 Cond", "84 Cond", "67 Cond", "87 Cond",
]


def knob(name, default=0.5, id=None):
    """From 0 to 10, as on most gear."""
    return {"id": id or name.replace(" ", ""), "name": name, "type": 1, "show": KNOB,
            "min": 0.0, "max": 1.0, "default": default}


def between(name, low, high, default, show, id=None):
    """A knob with a range of its own."""
    return {"id": id or name.replace(" ", ""), "name": name, "type": 1, "show": show,
            "min": low, "max": high, "default": default}


def switch(name, default=False, id=None, show="off_on"):
    """On or off."""
    return {"id": id or name.replace(" ", ""), "name": name, "type": 2, "show": show,
            "min": False, "max": True, "default": default}


def menu(name, low, high, default, show, id=None):
    """One of several."""
    return {"id": id or name.replace(" ", ""), "name": name, "type": 0, "show": show,
            "min": low, "max": high, "default": default}


def level(default=0.0):
    """How loud it is, in decibels."""
    return between("Level", -40.0, 10.0, default, "decibels")


def sync(number="", what="", default=6):
    """A length in notes, and whether to use it. Both are hidden behind one on the pedal."""
    return [
        menu(f"Note Sync{what}", 1, len(NOTES), default, SYNC, f"SyncSelect{number or 1}"),
        switch(f"Tempo Sync{what}", False, f"TempoSync{number or 1}"),
    ]


MIX = knob("Mix")
LOW_CUT = between("Low Cut", 20.0, 400.0, 20.0, "hertz")
HIGH_CUT = between("High Cut", 1000.0, 20000.0, 20000.0, "hertz")
AMP = [
    knob("Drive"), knob("Bass"), knob("Mid"), knob("Treble"), knob("Presence"),
    knob("Ch Vol", 0.7), knob("Master", 0.8), knob("Sag"), knob("Hum"), knob("Ripple"),
    knob("Bias"), knob("Bias X"),
]
PREAMP = [
    knob("Drive"), knob("Bass"), knob("Mid"), knob("Treble"), knob("Master", 0.8),
    knob("Ch Vol", 0.7), knob("Sag"), knob("Hum"),
]


def cab(mics):
    """A cab, with its microphone."""
    return [
        menu("Mic", 0, 11, 0, mics),
        knob("Position", 0.4),
        between("Distance", 1.0, 10.0, 2.0, "inches"),
        between("Angle", 0.0, 40.0, 0.0, "degrees"),
        LOW_CUT, HIGH_CUT, level(),
    ]


OLD_CAB = [
    between("Distance", 1.0, 10.0, 3.0, "inches"),
    between("Low Cut", 20.0, 400.0, 20.0, "hertz"),
    HIGH_CUT, knob("Early Reflections", 0.0), level(),
]
DRIVE = [knob("Gain"), knob("Tone"), knob("Level")]
PEDAL = [knob("Position", 0.0, "Pedal"), knob("Mix", 1.0), level()]
ROOMS = [
    between("Decay", 0.1, 10.0, 2.0, "seconds"),
    between("Predelay", 0.0, 0.25, 0.02, "milliseconds"),
    LOW_CUT, HIGH_CUT, knob("Mix", 0.3), level(),
]

# ---------- Models: file, type, shelf, id, name, picture, numbers, knobs ----------

BOTH = ("Mono", "Stereo")
MODELS = [
    ("distortion", 1, BOTH, "HD2_DistMinotaur", "Minotaur", "drive", (100, 112), DRIVE),
    ("distortion", 1, BOTH, "HD2_DistScream808", "Scream 808", "drive", (101, 113), DRIVE),
    ("distortion", 1, BOTH, "HD2_DistTriangleFuzz", "Triangle Fuzz", "drive", (103, 115),
     [knob("Sustain"), knob("Tone"), knob("Level")]),
    ("distortion", 1, BOTH, "HD2_DistArbitratorFuzz", "Arbitrator Fuzz", "drive", (95, 107),
     [knob("Fuzz"), knob("Level")]),
    ("distortion", 1, BOTH, "HD2_DistRamsHead", "Bighorn Fuzz", "drive", (566, 567),
     [knob("Sustain"), knob("Tone"), knob("Level")]),
    ("distortion", 1, BOTH, "HD2_DistVerminDist", "Vermin Dist", "drive", (106, 118),
     [knob("Gain"), knob("Filter"), knob("Level")]),
    *(("distortion", 1, ("Legacy",), f"HD2_DM4{id}", name, "drive", (number,),
       [knob("Drive"), knob("Bass"), knob("Mid"), knob("Treble"), knob("Output")])
      for id, name, number in [
          ("BuzzSaw", "Buzz Saw", 418), ("ColorDrive", "Colordrive", 420),
          ("FacialFuzz", "Facial Fuzz", 421), ("FuzzPi", "Fuzz Pi", 422),
          ("HeavyDistortion", "Heavy Dist", 423), ("JumboFuzz", "Jumbo Fuzz", 425),
          ("OctaveFuzz", "Octave Fuzz", 428), ("Overdrive", "Overdrive", 429),
          ("TubeDrive", "Tube Drive", 434),
      ]),
    ("gate", 2, BOTH, "HD2_GateNoiseGate", "Noise Gate", "dynamics", (123, 128),
     [between("Threshold", -80.0, 0.0, -50.0, "decibels"),
      between("Decay", 0.01, 2.0, 0.2, "milliseconds"), level()]),
    ("compressor", 2, BOTH, "HD2_CompressorRedSqueeze", "Red Squeeze", "dynamics", (121, 126),
     [knob("Sensitivity"), knob("Mix", 1.0), level()]),
    ("eq", 3, BOTH, "HD2_EQSimple3Band", "Simple EQ", "eq", (132, 136),
     [between("Low Gain", -10.0, 10.0, 0.0, "decibels"),
      between("Mid Freq", 200.0, 5000.0, 800.0, "hertz"),
      between("Mid Gain", -10.0, 10.0, 0.0, "decibels"),
      between("High Gain", -10.0, 10.0, 0.0, "decibels"), level()]),
    ("eq", 3, BOTH, "HD2_CaliQ", "Cali Q Graphic", "eq", (323, 324),
     [between(band, -10.0, 10.0, 0.0, "decibels")
      for band in ("80Hz", "240Hz", "750Hz", "2200Hz", "6600Hz")] + [level()]),
    ("modulation", 4, BOTH, "HD2_Chorus70sChorus", "70s Chorus", "modulation", (154, 165),
     [knob("Chorus Rate", id="ChorusIntensity"),
      switch("Mode", show="chorus_vibrato"),
      between("Vibrato Rate", 0.1, 12.0, 4.0, "slow_hertz"), knob("Vibrato Depth"), MIX, level(),
      between("Headroom", -10.0, 10.0, 0.0, "decibels"),
      *sync(1, " (Chorus)"), *sync(2, " (Vibrato)")]),
    ("modulation", 4, BOTH, "HD2_Chorus", "Chorus", "modulation", (155, 166),
     [between("Speed", 0.1, 12.0, 1.0, "slow_hertz"), knob("Depth"),
      between("Predelay", 0.0, 0.05, 0.01, "milliseconds"),
      menu("Wave Shape", 0, 1, 0, "waves"), knob("Tone"), MIX, level(), *sync()]),
    ("modulation", 4, BOTH, "HD2_PhaserScriptModPhase", "Script Mod Phase", "modulation", (159, 171),
     [between("Rate", 0.1, 12.0, 1.0, "slow_hertz"), knob("Mix"), level(), *sync()]),
    ("modulation", 4, ("Legacy",), "HD2_MM4ScriptPhase", "Script Phase", "modulation", (472,),
     [between("Speed", 0.1, 12.0, 1.0, "slow_hertz"), level(), *sync()]),
    ("modulation", 4, ("Legacy",), "HD2_MM4Phaser", "Phaser", "modulation", (467,),
     [between("Speed", 0.1, 12.0, 1.0, "slow_hertz"), knob("Depth"), knob("Feedback"),
      menu("Stage", 0, 3, 0, "stages"), knob("Mix"), level(), *sync()]),
    ("modulation", 4, BOTH, "HD2_TremoloOpticalTrem", "Optical Trem", "modulation", (163, 179),
     [between("Speed", 0.1, 12.0, 5.0, "slow_hertz"), knob("Intensity"), level(), *sync()]),
    ("modulation", 4, ("Stereo",), "HD2_RotaryVibeRotary", "Vibe Rotary", "modulation", (177,),
     [switch("Speed", show="slow_fast"), between("SlowSpeed", 0.1, 3.0, 0.8, "slow_hertz"),
      between("FastSpeed", 3.0, 12.0, 6.5, "slow_hertz"), menu("RampTime", 0, 10, 5, "plain"),
      knob("Drive"), knob("Speaker Blend", id="Blend"), MIX, level(),
      between("Headroom", -10.0, 10.0, 0.0, "decibels"), *sync(), *sync(2, " 2")]),
    ("modulation", 4, ("Legacy",), "HD2_MM4PitchVibrato", "Pitch Vibrato", "modulation", (468,),
     [between("Speed", 0.1, 12.0, 4.0, "slow_hertz"), knob("Depth"), knob("Rise"),
      knob("VolSens", id="Volsens"), MIX, level(),
      switch("Rise Time Switch", id="RiseTimeSwitch"), *sync()]),
    ("delay", 5, BOTH, "HD2_DelaySimpleDelay", "Simple Delay", "delay", (80, 92),
     [between("Time", 0.0, 1.5, 0.45, "milliseconds"), knob("Feedback", 0.3), knob("Mix", 0.3),
      level(), *sync()]),
    ("delay", 5, BOTH, "HD2_DelayTransistorTape", "Transistor Tape", "delay", (82, 94),
     [between("Time", 0.0, 1.5, 0.38, "milliseconds"), knob("Feedback", 0.3),
      knob("Wow/Flutter", id="WowFlutter"), knob("Mix", 0.3), level(),
      between("Headroom", -10.0, 10.0, 0.0, "decibels"), *sync()]),
    ("reverb", 6, ("Stereo",), "HD2_ReverbHall", "Hall", "reverb", (243,), ROOMS),
    ("reverb", 6, ("Stereo",), "HD2_ReverbRoom", "Room", "reverb", (247,), ROOMS),
    ("pitch-synth", 7, BOTH, "HD2_PitchPitchWham", "Pitch Wham", "treadle", (182, 184),
     [knob("Pedal Position", 0.0, "Pedal"),
      menu("Heel Pitch", -24, 24, 0, "semitones", "Heel"),
      menu("Toe Pitch", -24, 24, 12, "semitones", "Toe"), knob("Mix", 1.0), level()]),
    ("filter", 8, BOTH, "HD2_FilterMutantFilter", "Mutant Filter", "filter", (137, 139),
     [menu("Mode", 0, 2, 0, "passes"), knob("Peak"), knob("Gain"),
      switch("Range", show="low_high"), switch("Drive", show="down_up"), knob("Mix", 1.0), level()]),
    ("wah", 9, BOTH, "HD2_WahUKWah846", "UK Wah 846", "treadle", (272, 282), PEDAL),
    ("wah", 9, BOTH, "HD2_WahTeardrop310", "Teardrop 310", "treadle", (270, 280), PEDAL),
    *(("amp", 11, ("Guitar",), f"HD2_Amp{id}", name, "amp", (number,), knobs)
      for id, name, number, knobs in [
          ("WhoWatt100", "WhoWatt 100", 44, AMP),
          ("TweedBluesNrm", "Tweed Blues Nrm", 38, AMP),
          ("USDoubleNrm", "US Double Nrm", 41, AMP),
          ("USDoubleVib", "US Double Vib", 42, AMP),
          ("BritPlexiNrm", "Brit Plexi Nrm", 17, AMP),
          ("Brit2204", "Brit 2204", 10, AMP),
          ("CaliRectifire", "Cali Rectifire", 18, AMP),
          ("GermanMahadeva", "German Mahadeva", 22, AMP),
          ("EVPanamaRed", "EV Panama Red", 823,
           [knob("Gain"), knob("Low"), knob("Mid"), knob("High"), *AMP[4:]]),
          ("A30FawnNrm", "A30 Fawn Nrm", 8, [*AMP[:2], knob("Cut"), *AMP[3:]]),
      ]),
    *(("amp", 11, ("Bass",), f"HD2_AmpSVBeast{id}", f"Ampeg SVT {id}", "amp", (number,),
       [*AMP[:3], menu("Mid Freq", 0, 2, 1, "plain"), AMP[3], *AMP[5:]])
      for id, number in [("Nrm", 5), ("Brt", 4)]),
    ("preamp", 12, ("Guitar",), "HD2_PreampBrit2204", "Brit 2204", "preamp", (196,), PREAMP),
    ("preamp", 12, ("Guitar",), "HD2_PreampUSDoubleNrm", "US Double Nrm", "preamp", (227,), PREAMP),
    ("preamp", 12, ("Guitar",), "HD2_PreampPVVitriolLead", "PV Vitriol Lead", "preamp", (747,),
     [knob("PreGain"), knob("Bass"), knob("Mid"), knob("Treble"), knob("Post Gain"),
      knob("Ch Vol", 0.7), knob("Master", 0.8), knob("Sag"), knob("Hum")]),
    *(("cabmicirs", 13, ("Single",), f"HD2_CabMicIr_{id}", name, picture, (number,), cab("cabMICir"))
      for id, name, picture, number in [
          ("1x12USDeluxe", "1x12 US Deluxe", "cab1", 709),
          ("2x12DoubleC12N", "2x12 Double C12N", "cab2", 710),
          ("2x12BlueBell", "2x12 Blue Bell", "cab2", 701),
          ("4x10TweedP10R", "4x10 Tweed P10R", "cab4", 711),
          ("4x12Greenback25", "4x12 Greenback 25", "cab4", 714),
          ("4x12BritV30", "4x12 Brit V30", "cab4", 692),
          ("4x12CaliV30", "4x12 Cali V30", "cab4", 693),
          ("4x12UberV30", "4x12 Uber V30", "cab4", 697),
          ("4x12XXLV30", "4x12 XXL V30", "cab4", 698),
          ("4x12WhoWatt100", "4x12 WhoWatt 100", "cab4", 809),
      ]),
    ("cabmicirs", 13, ("Single",), "HD2_CabMicIr_8x10SVTAV", "8x10 SVT AV", "cab4", (716,),
     cab("cabMICirBass")),
    ("cabmicirswithpan", 13, ("Dual",), "HD2_CabMicIr_4x12UberV30WithPan", "4x12 Uber V30", "cab4",
     (738,), [*cab("cabMICir"), knob("Pan", id="Pan") | {"show": "pan"},
              between("Delay", 0.0, 0.04, 0.0, "milliseconds")]),
    ("cab", 13, ("Single Legacy",), "HD2_Cab4x12UberT75", "4x12 Uber T75", "cab4", (69,), OLD_CAB),
    ("fixed", 14, ("Single",), "HD2_ImpulseResponse1024", "IR 1024", "ir", (149,),
     [menu("IR Select", 0, 127, 0, "places", id="Index"), LOW_CUT, HIGH_CUT, knob("Mix", 1.0), level()]),
    ("volumepan", 15, BOTH, "HD2_VolPanGain", "Gain", "volume", (260, 262),
     [between("Gain", -40.0, 10.0, 0.0, "decibels")]),
    ("volumepan", 15, BOTH, "HD2_VolPanVol", "Volume", "treadle", (261, 264),
     [knob("Position", 1.0, "Pedal"), switch("Curve", id="VolumeTaper", show="tapers")]),
    ("sendreturn", 16, ("Mono",), "HD2_SendMono1", "Send 1", "send", (250,),
     [level() | {"id": "Send", "name": "Send"}, level() | {"id": "DryThru", "name": "Dry Thru"}]),
    ("sendreturn", 16, ("Mono",), "HD2_SendMono3", "Send 3", "send", (252,),
     [level() | {"id": "Send", "name": "Send"}, level() | {"id": "DryThru", "name": "Dry Thru"}]),
    ("sendreturn", 16, ("Stereo",), "HD2_SendStereo1_2", "Send 1/2", "send", (254,),
     [level() | {"id": "Send", "name": "Send"}, level() | {"id": "DryThru", "name": "Dry Thru"}]),
    ("fixed", 17, BOTH, "HD2_Looper", "6 Switch Looper", "looper", (152, 153),
     [level() | {"id": "Playback", "name": "Playback"},
      level() | {"id": "Overdub", "name": "Overdub"},
      LOW_CUT | {"id": "lowCut"}, HIGH_CUT | {"id": "highCut"}]),
    # The wiring. It is on no list, but every preset has it.
    ("io", None, (), "HD2_AppDSPFlowSplitY", "Split Y", None, (257,),
     [knob("Balance A"), knob("Balance B"), switch("Bypass", id="bypass")]),
    ("io", None, (), "HelixStomp_AppDSPFlowInput", "Input", None, (516,),
     [switch("Input Gate", id="noiseGate"),
      between("Threshold", -80.0, 0.0, -50.0, "decibels", "threshold"),
      between("Decay", 0.01, 1.5, 0.1, "milliseconds", "decay")]),
    # These are in the presets under tests/fixtures.
    ("cab", 13, ("Single Legacy",), "HD2_Cab2x12DoubleC12N", "2x12 Double C12N", "cab2", (54,), OLD_CAB),
    ("delay", 5, ("Mono",), "HD2_DelayBucketBrigade", "Bucket Brigade", "delay", (76,),
     [between("Time", 0.0, 1.5, 0.3, "milliseconds"), knob("Feedback", 0.3), knob("Noise", 0.2),
      knob("Mix", 0.3), level(), between("Headroom", -10.0, 10.0, 0.0, "decibels"), *sync()]),
    ("eq", 3, ("Mono",), "HD2_EQLowShelfHighShelf", "Low/High Shelf", "eq", (527,),
     [between("Low Gain", -10.0, 10.0, 0.0, "decibels"), between("Low Freq", 20.0, 1000.0, 200.0, "hertz"),
      between("High Gain", -10.0, 10.0, 0.0, "decibels"),
      between("High Freq", 500.0, 20000.0, 4000.0, "hertz"), level()]),
    ("reverb", 6, ("Mono",), "VIC_DynPlate", "Dynamic Plate", "reverb", (635,),
     [between("Decay", 0.1, 60.0, 3.0, "seconds"),
      between("Predelay", 0.0, 0.5, 0.02, "milliseconds", "PreDelay"),
      between("Damping", 100.0, 20000.0, 5000.0, "hertz"),
      knob("Rate", id="MatrFreq"), knob("Depth", id="VarDelayAmpl"), knob("Mix", 0.3),
      between("Low Freq", 20.0, 1000.0, 100.0, "hertz", "BassFreq"),
      between("Low Boost", 0.0, 12.0, 0.0, "decibels", "BassBoost"), LOW_CUT, HIGH_CUT, level()]),
]
TYPES = {
    1: ("Distortion", "Dist"), 2: ("Dynamics", "Dyn"), 3: ("EQ", "EQ"), 4: ("Modulation", "Mod"),
    5: ("Delay", "Delay"), 6: ("Reverb", "Verb"), 7: ("Pitch/Synth", "Pitch"),
    8: ("Filter", "Filter"), 9: ("Wah", "Wah"), 11: ("Amp", "Amp"), 12: ("Preamp", "Pre"),
    13: ("Cab", "Cab"), 14: ("IR", "IR"), 15: ("Volume/Pan", "Vol"),
    16: ("Send/Return", "Send"), 17: ("Looper", "Loop"),
}
CABS = {
    "WhoWatt100": "4x12WhoWatt100", "TweedBluesNrm": "4x10TweedP10R",
    "USDoubleNrm": "2x12DoubleC12N", "USDoubleVib": "2x12DoubleC12N",
    "BritPlexiNrm": "4x12Greenback25", "Brit2204": "4x12BritV30", "CaliRectifire": "4x12CaliV30",
    "GermanMahadeva": "4x12UberV30", "EVPanamaRed": "4x12XXLV30",
    "A30FawnNrm": "2x12BlueBell", "SVBeastNrm": "8x10SVTAV",
    "SVBeastBrt": "8x10SVTAV",
}

# ---------- How values are worded ----------

WORDED = {
    KNOB: {"dspToDisplayScale": 10, "format": "%.1f"},
    "plain": {"format": "%.0f"},
    "decibels": {"format": "%.1f", "formatUnits": "%+.1f dB"},
    "hertz": {"format": [
        {"lowerBound": 0, "upperBound": 1000, "formatUnits": "%.0f Hz"},
        {"lowerBound": 1000, "upperBound": 99999, "formatUnits": "%.1f kHz", "unitsMultiplier": 0.001},
    ]},
    "slow_hertz": {"format": "%.1f", "formatUnits": "%.1f Hz"},
    "seconds": {"format": "%.1f", "formatUnits": "%.1f s"},
    "milliseconds": {"dspToDisplayScale": 1000, "format": "%.0f", "formatUnits": "%.0f ms"},
    "inches": {"format": "%.1f", "formatUnits": '%.1f "'},
    "degrees": {"format": "%.0f", "formatUnits": "%.0f deg"},
    "semitones": {"format": "%+.0f"},
    "pan": {"dspToDisplayScale": 1, "format": [
        {"lowerBound": -101, "upperBound": -0.5, "formatUnits": "Left %.0f", "unitsMultiplier": -1},
        {"lowerBound": -0.5, "upperBound": 0.5, "formatUnits": "Center"},
        {"lowerBound": 0.5, "upperBound": 101, "formatUnits": "Right %.0f"},
    ]},
    SYNC: {"format": NOTES},
    "off_on": {"format": ["Off", "On"]},
    "slow_fast": {"format": ["Slow", "Fast"]},
    "low_high": {"format": ["Low", "High"]},
    "down_up": {"format": ["Down", "Up"]},
    "chorus_vibrato": {"format": ["Chorus", "Vibrato"]},
    "tapers": {"format": ["Linear", "Logarithmic"]},
    "waves": {"format": ["Sine", "Triangle"]},
    "passes": {"format": ["Low Pass", "Band Pass", "High Pass"]},
    "stages": {"format": ["4 Stage", "8 Stage", "12 Stage", "16 Stage"]},
    "places": {"format": ["-"] * 128},
    "cabMICir": {"format": GUITAR_MICS},
    "cabMICirBass": {"format": [
        "7 Dynamic", "12 Dynamic", "20 Dynamic", "40 Dynamic", "52 Dynamic", "88 Dynamic",
        "112 Dynamic", "D6 Dynamic", "84 Ribbon", "121 Ribbon", "47 Cond", "47 Cond FET",
    ]},
    "mic": {"format": [
        "57 Dynamic", "409 Dynamic", "421 Dynamic", "30 Dynamic", "20 Dynamic", "7 Dynamic",
        "12 Dynamic", "112 Dynamic", "121 Ribbon", "160 Ribbon", "4038 Ribbon", "414 Cond",
        "84 Cond", "67 Cond", "87 Cond", "47 Cond",
    ]},
}

# ---------- Pictures: one for each type, in plain shapes ----------

DARK, METAL, PALE, BLACK = (38, 40, 46), (190, 194, 202), (235, 236, 240), (16, 17, 20)
COLORS = {
    "drive": (214, 118, 52), "dynamics": (196, 172, 60), "eq": (128, 168, 72),
    "modulation": (74, 128, 200), "delay": (62, 160, 128), "reverb": (142, 106, 196),
    "filter": (186, 88, 140), "treadle": (92, 98, 112), "volume": (92, 98, 112),
    "amp": (74, 66, 62), "preamp": (74, 66, 62), "cab1": (74, 66, 62), "cab2": (74, 66, 62),
    "cab4": (74, 66, 62), "ir": (62, 130, 150), "send": (110, 116, 130), "looper": (180, 72, 72),
}


def box(x, y, wide, high, round_, color):
    """A box with round corners, by its middle."""
    def distance(px, py):
        """How far outside of it a place is."""
        dx, dy = abs(px - x) - wide / 2 + round_, abs(py - y) - high / 2 + round_
        return (max(dx, 0) ** 2 + max(dy, 0) ** 2) ** 0.5 + min(max(dx, dy), 0) - round_
    return distance, color


def disc(x, y, radius, color):
    """A disc, by its middle."""
    return (lambda px, py: ((px - x) ** 2 + (py - y) ** 2) ** 0.5 - radius), color


def ring(x, y, radius, thick, color):
    """A circle's line."""
    return (lambda px, py: abs(((px - x) ** 2 + (py - y) ** 2) ** 0.5 - radius) - thick / 2), color


def dial(x, y, radius):
    """A knob, turned up to the middle."""
    return [disc(x, y, radius, BLACK), box(x, y - radius / 2, 3, radius * 0.8, 1, PALE)]


def shapes(kind):
    """What a picture consists of, from back to front."""
    color = COLORS[kind]
    lighter = tuple(min(255, c + 28) for c in color)
    if kind.startswith("cab"):
        many = int(kind[3:])
        spots = {1: [(80, 80)], 2: [(50, 80), (110, 80)],
                 4: [(53, 53), (107, 53), (53, 107), (107, 107)]}[many]
        size = 34 if many == 1 else 22
        case = [box(80, 80, 140, 100 if many == 2 else 136, 10, color),
                box(80, 80, 124, 84 if many == 2 else 120, 5, DARK)]
        return case + [part for x, y in spots for part in (
            disc(x, y, size, BLACK), ring(x, y, size, 3, METAL), disc(x, y, size * 0.35, METAL))]
    if kind == "amp":
        slats = [box(80, y, 120, 2, 1, color) for y in range(88, 116, 7)]
        return [box(80, 84, 148, 84, 9, color), box(80, 100, 128, 38, 4, DARK), *slats,
                box(80, 62, 128, 24, 3, METAL)] + [p for x in range(30, 131, 20) for p in dial(x, 62, 7)]
    if kind == "preamp":
        return [box(80, 80, 148, 54, 5, color), box(80, 80, 132, 42, 3, lighter)] + [
            part for x in range(36, 125, 22) for part in dial(x, 80, 9)]
    if kind == "treadle":
        return [box(80, 80, 70, 140, 14, color), box(80, 80, 56, 124, 9, DARK)] + [
            box(80, y, 44, 4, 2, METAL) for y in range(32, 133, 12)]
    pedal = [box(28, 62, 10, 16, 3, METAL), box(132, 62, 10, 16, 3, METAL),
             box(80, 80, 96, 136, 10, color), box(80, 52, 82, 66, 6, lighter)]
    foot = [disc(80, 122, 13, METAL), disc(80, 122, 8, PALE), disc(80, 97, 4, (240, 70, 60))]
    if kind == "eq":
        tops = zip(range(50, 111, 15), (42, 58, 50, 64, 46))
        face = [part for x, y in tops for part in (box(x, 52, 3, 50, 1, BLACK), box(x, y, 11, 7, 2, PALE))]
    elif kind == "ir":
        heights = (8, 44, 30, 36, 18, 22, 10, 12, 6)
        face = [box(48 + 8 * i, 52, 4, high, 2, PALE) for i, high in enumerate(heights)]
    elif kind == "looper":
        face = [ring(80, 52, 20, 6, PALE), box(98, 40, 14, 14, 0, lighter), box(101, 46, 12, 5, 2, PALE)]
    elif kind == "send":
        face = [part for x in (60, 100) for part in (disc(x, 52, 14, METAL), disc(x, 52, 7, BLACK))]
    elif kind == "volume":
        face = dial(80, 52, 22)
    elif kind in ("delay", "reverb"):
        face = [part for x in (56, 104) for y in (38, 66) for part in dial(x, y, 10)]
    else:
        face = dial(54, 42, 11) + dial(106, 42, 11) + dial(80, 66, 11)
    return pedal + face + foot


def draw(kind):
    """The picture as a PNG file. What is around the shapes is see-through."""
    parts = shapes(kind)
    rows = bytearray()
    for y in range(SIZE):
        rows.append(0)
        for x in range(SIZE):
            red = green = blue = alpha = 0.0
            for distance, color in parts:
                cover = min(1.0, max(0.0, 0.5 - distance(x + 0.5, y + 0.5)))
                if cover:
                    red, green, blue = (
                        c * cover + was * (1 - cover) for c, was in zip(color, (red, green, blue)))
                    alpha = cover + alpha * (1 - cover)
            back = (round(c / alpha) if alpha else 0 for c in (red, green, blue))
            rows += bytes((*back, round(alpha * 255)))

    def chunk(name, data):
        """One part of a PNG file."""
        body = name + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))
    head = struct.pack(">IIBBBBB", SIZE, SIZE, 8, 6, 0, 0, 0)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(bytes(rows), 9))
            + chunk(b"IEND", b""))


# ---------- The files ----------


def model_files():
    """The models with their knobs, by the name of the file they go in."""
    files = {}
    for file, *_, id, name, _, _, knobs in MODELS:
        model = {"symbolicID": id, "name": name, "params": [
            {"symbolicID": k["id"], "name": k["name"], "valueType": k["type"],
             "displayType": k["show"], "min": k["min"], "max": k["max"], "default": k["default"]}
            for k in knobs]}
        if id.startswith("HD2_Amp"):
            link = f"HD2_CabMicIr_{CABS[id.removeprefix('HD2_Amp')]}"
            model |= {"cablink": link, "ircablink": link}
        files.setdefault(f"{file}.models", []).append(model)
    return files


def catalog():
    """What is on which shelf, and its picture."""
    categories = []
    for number, (name, short) in TYPES.items():
        shelves = {}
        for _, kind, on, id, title, picture, _, _ in MODELS:
            for shelf in on if kind == number else ():
                shelves.setdefault(shelf, []).append({"id": id, "name": title, "image": f"{picture}.png"})
        categories.append({"id": number, "name": name, "shortName": short, "color": "0x808080",
                           "subcategories": [{"name": shelf, "models": models}
                                             for shelf, models in shelves.items()]})
    return {"categories": categories}


# What some have besides their knobs. The pretend pedal keeps a place for each, as the real one does.
ALSO = {
    92: "Time Feedback Mix Level Scale SyncSelect1 TempoSync1",
    94: "Time Feedback WowFlutter Scale Spread Mix Level Headroom SyncSelect1 TempoSync1",
    165: "ChorusIntensity Mode VibratoRate VibratoDepth Spread Stereo Mix Level Headroom"
         " SyncSelect1 TempoSync1 SyncSelect2 TempoSync2",
    166: "Speed Depth Predelay WaveShape Tone Spread Mix Level SyncSelect1 TempoSync1",
    171: "Rate Spread Mix Level SyncSelect1 TempoSync1",
    179: "Speed Intensity Spread Level SyncSelect1 TempoSync1",
    152: "Playback Overdub lowCut highCut Slow Reverse OverdubEnable Once Undo PendingState",
    516: "noiseGate threshold decay select gain guitarSenseL guitarSenseR",
}
ALSO[153] = ALSO[152]


def symbols():
    """Everything in the place of its number, with the order of its knobs."""
    known = {}
    for _, _, shelves, id, _, _, numbers, knobs in MODELS:
        # Only what comes in both, or in one of the two, says so in its name.
        ends = shelves if set(shelves) <= set(BOTH) and not id[-1].isdigit() else ("",) * len(numbers)
        if len(numbers) == 2:
            ends = BOTH
        if id.startswith(("HD2_Rotary", "HD2_Reverb", "HD2_EQLow", "HD2_DelayBucket", "VIC_")):
            ends = shelves
        if id.startswith("HD2_ImpulseResponse"):
            ends = ("Mono",)
        for number, end in zip(numbers, ends or ("",)):
            own = [k["id"] for k in knobs] + ["IrData"] * id.startswith("HD2_CabMicIr_")
            order = ALSO[number].split() if number in ALSO else own
            known[number] = {"symbol": id + end, "parameters": order}
    return [known.get(number, {"symbol": f"Unused{number}", "parameters": []})
            for number in range(max(known) + 1)]


def write(name, content):
    """One file, laid out the same on every computer."""
    text = json.dumps(content, ensure_ascii=False, indent=1)
    (OUT / name).write_text(text + "\n", encoding="utf-8", newline="\n")


MARK = "While this file is here, the app does not use this folder with a real pedal, whatever its name.\n"


def main():
    """Write the whole folder."""
    pictures = OUT / "icons_models"
    pictures.mkdir(parents=True, exist_ok=True)
    for name, models in model_files().items():
        write(name, models)
    write("HX_ModelCatalog.json", catalog())
    write("HelixControls.json", WORDED)
    write("Helix.sym", symbols())
    (OUT / "PRACTICE-SET").write_text(MARK, encoding="utf-8", newline="\n")
    for kind in COLORS:
        (pictures / f"{kind}.png").write_bytes(draw(kind))
    print(f"Wrote {len(MODELS)} models and {len(COLORS)} pictures to {OUT}")


if __name__ == "__main__":
    main()
