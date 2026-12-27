// The list of things that is done to the real pedal and to both pretend ones, to compare what they answer. Each
// part begins with an empty slot, and writes only to the two slots in `at`. Nothing here says what is right: that
// is what the real pedal did. `compare.mjs` tells what is different.
//
// What is refused has to be refused by the app itself, before the pedal hears of it. `tests/rehearsal.rs` checks
// that. Nothing here may find out what happens to a pedal that is asked for something it does not have.

import { REFUSED, storedSound } from "./recording.mjs";

const NAME = "Alike";
const DRIVE = "Scream 808";
const AMP = "WhoWatt 100";
const CHORUS = "70s Chorus";
const DELAY = "Transistor Tape";
const EVERY_KIND = 2; // how many models of each kind to look at

const FILES = "files and earlier versions";
const NO_FILES = "--simulate has no files, backups or earlier versions";

const find = (phone, name) => phone.state.blocks.find((b) => b.name === name);
const knob = (phone, name, index) => find(phone, name).params[index];
/** The last free place of the first path. Not all of them give the places of two paths in the same order. */
const lastSpot = ({ state: { spots } }) => (
  spots.filter((s) => s.lane === 0).toSorted((a, b) => a.position - b.position).at(-1).id
);
/** A place on the way from one end of a knob to the other. */
const between = ({ min, max }, share) => min + (max - min) * share;

/** Steps that many parts need, each as one line in the recording. */
function stepsFor({ phone, at, models, recording }) {
  const step = (...all) => recording.step(...all);
  const edit = (what, type, more, isDone) => step(what, () => phone.edit(type, more), isDone);
  const steps = {
    step,
    edit,
    /** Something the app refuses. */
    refused: (what, type, more) => edit(what, type, more, REFUSED),
    refusedCommand: (what, command) => step(what, () => phone.send(command), REFUSED),
    load: (what = "load the slot again") => {
      const { epoch } = phone.state;
      const command = { type: "select_preset", index: phone.state.preset, discard: true };
      return step(what, () => phone.send(command), (s) => s.epoch !== epoch);
    },
    add: (name, { choice = 0, kind } = {}) => {
      const model = models.find((m) => m.name === name && (!kind || m.category === kind)).choices[choice];
      const count = phone.state.blocks.length;
      const more = { spot: lastSpot(phone), model: model.model, cab: model.cab };
      return edit(`add ${name}`, "add_block", more, (s) => s.blocks.length > count);
    },
    remove: (name) => {
      const count = phone.state.blocks.length;
      const more = { block: find(phone, name).id };
      return edit(`remove ${name}`, "remove_block", more, (s) => s.blocks.length < count);
    },
    turn: (what, name, index, value) => {
      const { id } = knob(phone, name, index);
      const before = phone.state;
      const more = { block: find(phone, name).id, param: id, value };
      return edit(`turn ${name}, ${knob(phone, name, index).name} ${what}`, "set_param", more, (s) => s !== before);
    },
    toggle: (name, enabled) => (
      edit(`switch ${name} ${enabled ? "on" : "off"}`, "set_enabled", { block: find(phone, name).id, enabled },
        () => find(phone, name).enabled === enabled)
    ),
    snapshot: (index) => (
      edit(`play snapshot ${index + 1}`, "select_snapshot", { index }, (s) => s.snapshot === index)
    ),
    save: () => edit("save", "save", {}, (s) => !s.edited),
    rename: (name) => (
      edit(`name it "${name}"`, "rename", { name }, () => phone.presets[phone.state.preset].name === name.trim())
    ),
    stored: () => recording.ask("ask for the version that is stored", "/saved", storedSound),
    /** Store it, and see what the pedal makes of it when it loads it. */
    keep: async () => {
      await steps.save();
      await steps.stored();
      await steps.load();
    },
    /** A sound with four blocks. */
    build: async () => {
      for (const name of [DRIVE, AMP, CHORUS, DELAY]) await steps.add(name);
      await steps.save();
      await steps.rename(NAME);
    },
    /** A job that writes slots, which the simulator does at once and says nothing about. */
    job: (what, command, isDone) => {
      const { backups } = phone.state;
      const isOver = (s) => !backups
        || (s.backups.version !== backups.version && s.backups.running === null && s.backups.restoring === null);
      return step(what, () => phone.send(command), (s) => isOver(s) && isDone(s));
    },
    nameIn: (index) => phone.presets[index].name,
    work: at.work,
    other: at.other,
  };
  return steps;
}

const PARTS = {
  "an empty slot": async ({ phone }, { edit, load, refused, stored, save, rename }) => {
    await load("load the slot");
    await stored();
    await refused("name a slot that nothing was saved in", "rename", { name: NAME });
    await refused("compare without changes", "compare", { saved: true });
    await refused("undo without changes", "undo");
    await refused("redo without changes", "redo");
    await edit("change the tempo", "set_tempo", { bpm: 97 }, (s) => Math.abs(s.tempo - 97) < 1);
    await save();
    await stored();
    await load();
    await rename(NAME);
    await edit("give it back its first name", "rename", { name: "New Preset" }, () => (
      phone.presets[phone.state.preset].name === "New Preset"
    ));
  },

  "models as they are when they are new": async ({ models }, { load, add, remove }) => {
    await load("load the slot");
    // An IR block would play the owner's own sounds, and some models only come with others.
    const some = models.filter((m) => m.kind !== "ir" && m.choices.length);
    const kinds = Map.groupBy(some, (m) => m.category);
    for (const [kind, all] of kinds) {
      for (const { name } of all.slice(0, EVERY_KIND)) {
        await add(name, { kind });
        await remove(name);
      }
    }
  },

  "knobs and what they are rounded to": async ({ phone }, { build, edit, turn, keep, load }) => {
    await load("load the slot");
    await build();
    for (const name of [DRIVE, AMP, CHORUS, DELAY]) {
      const { params } = find(phone, name);
      const isChoice = (p) => p.options.length > 0;
      for (const [index, param] of params.entries()) {
        if (isChoice(param)) await turn("to its last choice", name, index, param.max);
        else await turn("to a third", name, index, between(param, 1 / 3));
      }
      await turn("to its lowest", name, 0, params[0].min);
      await turn("to its highest", name, 0, params[0].max);
      await turn("to 0.123 of the way", name, 0, between(params[0], 0.123));
    }
    await keep();
    for (const bpm of [40, 240, 97.3, 120.55]) {
      await edit(`set the tempo to ${bpm}`, "set_tempo", { bpm }, (s) => Math.abs(s.tempo - bpm) < 1);
    }
    await keep();
  },

  "blocks added, moved, changed and switched": async (on, steps) => {
    const { phone, models } = on;
    const { build, edit, toggle, keep, load, add, remove, refused } = steps;
    await load("load the slot");
    await build();
    const [drive] = models.find((m) => m.name === DRIVE).choices;
    const move = (what, name, to) => {
      const { epoch } = phone.state;
      return edit(what, "move_block", { block: find(phone, name).id, to }, (s) => s.epoch !== epoch);
    };
    const change = (what, name, into, more = {}) => {
      const [choice] = models.find((m) => m.name === into).choices;
      const command = { block: find(phone, name).id, model: choice.model, cab: choice.cab, ...more };
      return edit(what, "change_block", command, (s) => s.blocks.some((b) => b.name === into));
    };
    await toggle(DRIVE, false);
    await toggle(AMP, false);
    await toggle(AMP, true);
    await move("move the first block to the third", DRIVE, find(phone, CHORUS).id);
    await move("move it to the front again", DRIVE, find(phone, AMP).id);
    await move("move the last block to the last free place", DELAY, lastSpot(phone));
    await keep();
    await toggle(DELAY, false);
    await change("change a block that is off for another model", DELAY, "Simple Delay");
    await change("change it back, and keep the knobs that both have", "Simple Delay", DELAY, { keep: true });
    await change("change an amp with a cab for another one", AMP, "Brit Plexi Nrm");
    await change("change an amp for a block with no cab", "Brit Plexi Nrm", "Simple Delay");
    await remove(CHORUS);
    await keep();
    for (let i = phone.state.blocks.filter((b) => b.part_of === null).length; i < 8; i += 1) await add(DRIVE);
    await refused("add a ninth block", "add_block", { spot: 5, model: drive.model, cab: null });
    await keep();
  },

  "snapshots": async ({ phone }, { build, edit, snapshot, toggle, turn, keep, load, refused }) => {
    await load("load the slot");
    await build();
    const rename = (index, name) => (
      edit(`name snapshot ${index + 1} "${name}"`, "rename_snapshot", { index, name },
        (s) => s.snapshots[index] === name.trim())
    );
    const copy = (from, to) => {
      const { epoch } = phone.state;
      // Nothing of it shows, but whoever writes the whole preset for it counts it as another one.
      const isDone = (s) => s.simulated || s.epoch !== epoch;
      return edit(`copy snapshot ${from + 1} to ${to + 1}`, "copy_snapshot", { from, to }, isDone);
    };
    await snapshot(1);
    await toggle(DRIVE, false);
    await turn("to its highest in snapshot 2", DRIVE, 0, knob(phone, DRIVE, 0).max);
    await snapshot(0);
    await snapshot(1);
    await rename(2, "Third");
    await rename(3, " A/b #1~|\" ");
    await copy(1, 2);
    await snapshot(2);
    await snapshot(3);
    await snapshot(2); // so that all go on from the same one, also a pedal that has no fourth
    await keep();
    await snapshot(1);
    await toggle(CHORUS, false);
    await copy(1, 0);
    await snapshot(0);
    await snapshot(1);
    await keep();
    await refused("copy a snapshot to itself", "copy_snapshot", { from: 0, to: 0 });
    await refused("copy one over the one that plays", "copy_snapshot", { from: 3, to: phone.state.snapshot });
    await refused("play a fifth snapshot", "select_snapshot", { index: 4 });
    await refused("name a fifth snapshot", "rename_snapshot", { index: 4, name: "Fifth" });
    await refused("give a snapshot no name", "rename_snapshot", { index: 0, name: " " });
    await refused("give a snapshot eleven letters", "rename_snapshot", { index: 0, name: "abcdefghijk" });
  },

  "assignments": async ({ phone, models }, { build, edit, snapshot, turn, keep, load, refused }) => {
    await load("load the slot");
    await build();
    const id = (name) => find(phone, name).id;
    const assign = (what, type, more) => {
      const before = JSON.stringify(phone.state.assignments);
      return edit(what, type, more, (s) => JSON.stringify(s.assignments) !== before);
    };
    const by = (name, index, what, controller) => (
      assign(`have ${what} ${name}, ${knob(phone, name, index).name}`, "assign_control",
        { block: id(name), param: knob(phone, name, index).id, controller })
    );
    const travel = (name, index, end, share) => {
      const param = knob(phone, name, index);
      const more = { block: id(name), param: param.id, end, value: between(param, share) };
      return assign(`move the ${end} of ${name}, ${param.name} to ${share} of the way`, "set_travel", more);
    };
    const footswitch = (what, more) => {
      const before = JSON.stringify(phone.state.footswitches);
      const plain = { number: 4, name: null, momentary: false, color: 0 };
      const isDone = (s) => JSON.stringify(s.footswitches) !== before;
      return edit(what, "set_footswitch", { footswitch: { ...plain, ...more } }, isDone);
    };
    await refused("set up a footswitch that does nothing", "set_footswitch", {
      footswitch: { number: 4, name: "Test", momentary: false, color: 0 },
    });
    await assign("have footswitch 4 switch the drive", "assign_switch", { block: id(DRIVE), number: 4 });
    await footswitch("name it and make it momentary", { name: "Test /1", momentary: true, color: 2 });
    await footswitch("take its name and color away", {});
    await assign("have footswitch 4 switch the chorus, too", "assign_switch", { block: id(CHORUS), number: 4 });
    await assign("have footswitch 5 switch the drive instead", "assign_switch", { block: id(DRIVE), number: 5 });
    await assign("have MIDI 20 switch the drive", "assign_midi", { block: id(DRIVE), cc: 20 });
    await by(AMP, 0, "pedal 1 move", { kind: "pedal", number: 1 });
    await travel(AMP, 0, "max", 0.5);
    await travel(AMP, 0, "min", 0.123);
    await by(AMP, 0, "pedal 2 instead move", { kind: "pedal", number: 2 });
    await by(AMP, 1, "MIDI 21 move", { kind: "midi", number: 21 });
    await by(AMP, 2, "footswitch 6 move", { kind: "footswitch", number: 6 });
    await by(DELAY, 0, "snapshots move", { kind: "snapshots" });
    await keep();
    await snapshot(1);
    await turn("to its highest in snapshot 2", DELAY, 0, knob(phone, DELAY, 0).max);
    await snapshot(0);
    await snapshot(1);
    await keep();
    await refused("move the end of a control that nothing moves", "set_travel",
      { block: id(CHORUS), param: 0, end: "max", value: knob(phone, CHORUS, 0).max });
    await edit("move a block with a footswitch", "move_block", { block: id(DRIVE), to: id(CHORUS) }, () => true);
    const [other] = models.find((m) => m.name === "Simple Delay").choices;
    await edit("change a block that snapshots move", "change_block",
      { block: id(DELAY), model: other.model, cab: null },
      (s) => s.blocks.some((b) => b.name === "Simple Delay"));
    await by(AMP, 0, "nothing move", null);
    await by(AMP, 2, "nothing move", null);
    await assign("have no footswitch switch the drive", "assign_switch", { block: id(DRIVE), number: null });
    await assign("have no MIDI switch the drive", "assign_midi", { block: id(DRIVE), cc: null });
    await keep();
  },

  "two paths": async ({ phone }, { build, edit, add, remove, toggle, keep, load, refused }) => {
    await load("load the slot");
    await build();
    const id = (name) => find(phone, name).id;
    const paths = (what, second, split, join) => {
      const { epoch } = phone.state;
      return edit(what, "set_paths", { paths: { second: second.map(id), split, join } }, (s) => s.epoch !== epoch);
    };
    const move = (what, name, to) => {
      const { epoch } = phone.state;
      return edit(what, "move_block", { block: id(name), to }, (s) => s.epoch !== epoch);
    };
    await paths("put the chorus on a second path beside the amp", [CHORUS], 1, 2);
    await keep();
    await paths("put the amp and the chorus there", [AMP, CHORUS], 1, 2);
    await toggle(AMP, false);
    await keep();
    await move("change the places of blocks on two paths", CHORUS, id(DELAY));
    await add("Simple Delay");
    const beside = phone.state.spots.find((s) => s.lane === 1);
    if (beside) await move("move the drive to the second path", DRIVE, beside.id);
    await keep();
    await refused("have the paths meet before they part", "set_paths",
      { paths: { second: [id(CHORUS)], split: 2, join: 1 } });
    await refused("put a block there that is not in the preset", "set_paths",
      { paths: { second: [7777], split: 0, join: 0 } });
    const second = phone.state.blocks.filter((b) => b.lane === 1 && b.part_of === null);
    for (const { name } of second.toSorted((a, b) => a.position - b.position)) await remove(name);
    await keep();
    await paths("put all on one path", [], 0, 0);
    await keep();
  },

  "undo, redo and A/B": async ({ phone }, steps) => {
    const { build, edit, refused, step, toggle, snapshot, add, save, load, stored } = steps;
    await load("load the slot");
    await build();
    const { min, max } = knob(phone, DRIVE, 0);
    const again = (type) => {
      const { epoch } = phone.state;
      return edit(type, type, {}, (s) => s.epoch !== epoch);
    };
    const compare = (saved) => (
      edit(saved ? "play the saved version" : "play the changes again", "compare", { saved },
        (s) => s.comparing === saved)
    );
    const turnTo = (value) => (
      phone.edit("set_param", { block: find(phone, DRIVE).id, param: knob(phone, DRIVE, 0).id, value })
    );
    await step("turn a knob twice in a row, which is one change", () => {
      turnTo(max);
      setTimeout(() => turnTo(min), 100);
    }, () => knob(phone, DRIVE, 0).value === min);
    await toggle(DRIVE, false);
    await add("Simple Delay");
    for (const type of ["undo", "undo", "undo", "redo", "redo"]) await again(type);
    await stored();
    await compare(true);
    await refused("change something meanwhile", "set_enabled", { block: find(phone, AMP).id, enabled: false });
    await compare(false);
    await snapshot(1);
    await again("undo");
    await save();
    await again("undo");
    await load();
  },

  "names": async ({ phone }, { build, rename, refused, load }) => {
    await load("load the slot");
    await build();
    const signs = ["a/b\\c \"d\" 'e'", "#$%&()*+,-.:;<=>", "?@[]^_`{|}~"];
    for (const name of ["ABCDEFGHijklmnop", "  Spaces  ", "two  spaces", ...signs]) await rename(name);
    await load();
    await refused("give it no name", "rename", { name: "   " });
    await refused("give it 17 letters", "rename", { name: "abcdefghijklmnopq" });
    await refused("give it letters with accents", "rename", { name: "Café" });
    await refused("give it an earlier epoch", "rename", { name: "Late", epoch: phone.state.epoch - 1 });
  },

  "slots": async ({ phone }, steps) => {
    const { build, toggle, step, job, refusedCommand, load, add, nameIn, work, other } = steps;
    await load("load the slot");
    await build();
    const copy = { type: "copy_preset", from: work, to: other, name: NAME };
    const move = { type: "move_preset", from: work, to: other, swap: true, name: NAME };
    const remove = (index) => ({ type: "delete_preset", index, name: NAME });
    await refusedCommand("copy it with another name", { ...copy, name: "Not this" });
    await refusedCommand("move it with another name", { ...move, name: "Not this" });
    await refusedCommand("delete it with another name", { ...remove(work), name: "Not this" });
    await job("copy it to the other slot", copy, () => nameIn(other) === NAME);
    await refusedCommand("copy it again, over what is there", copy);
    await toggle(DRIVE, false);
    await refusedCommand("load the other one, with changes", { type: "select_preset", index: other });
    await refusedCommand("change its place, with changes", move);
    await refusedCommand("delete it, with changes", remove(work));
    const play = (what, index) => (
      step(what, () => phone.send({ type: "select_preset", index, discard: true }), (s) => s.preset === index)
    );
    await play("load the other one all the same", other);
    await step("delete the one that plays", () => phone.send(remove(other)), () => nameIn(other) !== NAME);
    await add(DRIVE);
    await play("load the first one", work);
    await job("change places with an empty slot", move, (s) => s.preset === other);
    await play("load the empty one", work);
    await job("change places again", { ...move, from: other, to: work }, () => nameIn(work) === NAME);
    await refusedCommand("load a slot that does not exist", { type: "select_preset", index: 128 });
    await refusedCommand("move it to a slot that does not exist", { ...move, to: 128 });
    await refusedCommand("move it to where it is", { ...move, to: work });
  },

  "what else is refused": async ({ phone, models }, { build, refused, refusedCommand, load }) => {
    await load("load the slot");
    await build();
    const id = (name) => find(phone, name).id;
    const cab = phone.state.blocks.find((b) => b.part_of !== null).id;
    const { min, max } = knob(phone, DRIVE, 0);
    const [{ model }] = models.find((m) => m.name === DRIVE).choices;
    for (const [what, type, more] of [
      ["turn a knob too far", "set_param", { block: id(DRIVE), param: 0, value: max + 1 }],
      ["turn a knob too far back", "set_param", { block: id(DRIVE), param: 0, value: min - 1 }],
      ["turn a knob that is not there", "set_param", { block: id(DRIVE), param: 99, value: 0 }],
      ["turn a knob of a block that is not there", "set_param", { block: 7777, param: 0, value: 0 }],
      ["switch a block that is not there", "set_enabled", { block: 7777, enabled: true }],
      ["switch a cab", "set_enabled", { block: cab, enabled: false }],
      ["move a cab", "move_block", { block: cab, to: id(DRIVE) }],
      ["remove a cab", "remove_block", { block: cab }],
      ["change a cab", "change_block", { block: cab, model, cab: null }],
      ["have a footswitch switch a cab", "assign_switch", { block: cab, number: 1 }],
      ["move a block to where it is", "move_block", { block: id(DRIVE), to: id(DRIVE) }],
      ["move a block to a place that is not there", "move_block", { block: id(DRIVE), to: 7777 }],
      ["add a block in a place that is not there", "add_block", { spot: 7777, model, cab: null }],
      ["add a model that does not exist", "add_block", { spot: phone.state.spots[0].id, model: 999_999, cab: null }],
      ["change a block for a model that does not exist", "change_block",
        { block: id(DRIVE), model: 999_999, cab: null }],
      ["set a tempo that is too slow", "set_tempo", { bpm: 39 }],
      ["set a tempo that is too fast", "set_tempo", { bpm: 241 }],
      ["assign a ninth footswitch", "assign_switch", { block: id(DRIVE), number: 9 }],
      ["assign MIDI 128", "assign_midi", { block: id(DRIVE), cc: 128 }],
      ["assign a third pedal", "assign_control",
        { block: id(DRIVE), param: 0, controller: { kind: "pedal", number: 3 } }],
      ["assign a knob that is not there", "assign_control", { block: id(DRIVE), param: 99, controller: null }],
      ["give a footswitch a color that is not there", "set_footswitch",
        { footswitch: { number: 1, name: null, momentary: false, color: 12 } }],
      ["send an edit for an earlier preset", "set_tempo", { bpm: 60, epoch: phone.state.epoch - 1 }],
    ]) await refused(what, type, more);
    await refusedCommand("ask for something unknown", { type: "make_coffee" });
  },

  [FILES]: async ({ phone, recording }, { build, job, step, turn, keep, load, stored, nameIn, work }) => {
    await load("load the slot");
    await recording.ask("export an empty slot", `/presets/${work}`, () => ({ name: "a file" }));
    await build();
    await turn("to a third", DRIVE, 0, between(knob(phone, DRIVE, 0), 1 / 3));
    await keep();
    // The pedal's own bytes stay out of the recording. What HX Edit would see says the same in words.
    const described = ({ data }) => ({ name: data.meta.name, tone: data.tone });
    await recording.ask("export it", `/presets/${work}`, described);
    const file = await phone.fetch(`/presets/${work}`);
    const open = async (what, sent) => {
      let id = null;
      const read = (opened) => {
        ({ id } = opened);
        return { ...opened, id: "a number" };
      };
      await recording.ask(what, "/files", read, { method: "POST", body: JSON.stringify(sent) });
      return { type: "import", file: id, preset: 0, slot: work, discard: true };
    };
    const { epoch } = phone.state;
    const deletion = { type: "delete_preset", index: work, name: NAME };
    await step("delete it", () => phone.send(deletion), (s) => s.epoch !== epoch);
    const exact = await open("open the file", file);
    await job("import it", exact, () => nameIn(work) === NAME);
    await stored();
    await load();
    delete file.data.firewalker;
    const inWords = await open("open the file without the pedal's own copy", file);
    await job("import that, put together one step at a time", inWords, () => true);
    await stored();
    await load();
    await recording.ask("export that", `/presets/${work}`, described);
    await recording.ask("count the earlier versions", `/versions/${work}`, (all) => ({ some: all.length > 0 }));
  },
};

/** A slot can be blank and still have something of the owner's in it, such as names of snapshots. */
async function emptyBoth({ phone, slots, at }) {
  for (const index of [at.other, at.work]) {
    if (!slots[index].bytes) continue;
    const { version } = phone.state.backups;
    phone.send({ type: "delete_preset", index, name: slots[index].name });
    await phone.until("the slot is empty", (s) => s.backups.version !== version);
    await phone.settle();
  }
}

/** The same parts as checks of the set for the real pedal. */
export const ALIKE_CHECKS = Object.fromEntries(Object.entries(PARTS).map(([name, part]) => [name, async (on) => {
  if (name === FILES && !on.phone.state.backups) {
    on.recording.leave(name, NO_FILES);
    return;
  }
  await emptyBoth(on);
  on.recording.begin(name);
  await part(on, stepsFor(on));
}]));
