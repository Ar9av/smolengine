// Plays with a gamepad that is not there, through the code of the web page that reads one. node tests/pad.mjs
import { deepStrictEqual as same } from 'node:assert';
import { readFileSync } from 'node:fs';

const code = readFileSync(new URL('../web/player.js', import.meta.url), 'utf8').match(/\/\/ ---- A gamepad\n[^]*?(?=\n\/\/ ---- )/)[0];
let pad, state = 0, said = [], leans = {};
const say = (name) => (...all) => { said.push([name, ...all].join(' ')); };
const engine = { state: () => state, pause: say('pause'), again: say('again'), steer: (...n) => say('steer')(...n.map(Math.round)) };
const { hold, gamepad } = new Function('engine', 'key', 'lean', 'document', 'navigator', `${code}; return { hold, gamepad };`)(
  engine, (name, down) => say(down ? '+' : '-')(name), (name, part) => { leans[name] = part; }, { hasFocus: () => true }, { getGamepads: () => [null, pad] });
/** What happens when these buttons are down and the sticks are there. */
const now = (buttons = [], axes = [0, 0, 0, 0]) => {
  pad = { connected: true, axes, buttons: Array.from({ length: 16 }, (_, i) => ({ pressed: buttons.includes(i), value: buttons.includes(i) ? 0.5 : 0 })) };
  said = [];
  gamepad(0.1);
  return said.join(', ');
};

// The game says what B and the left trigger do, and the others get what is left, up to eleven.
const many = 'abcdefghi'.split('').map((c) => [c, [c.toUpperCase()]]);
hold({}, [...many, ['roll', ['R', 'PadB']], ['zoom', ['PadL2']]], []);
now();
same(now([1]), '+ R');
same(now([6]), '- R, + PadL2');
same(now([0, 2, 3, 7, 5, 4, 10, 11, 8]), `- PadL2, ${[...'ABCFEDGHI'].map((c) => `+ ${c}`).sort().join(', ')}`);
now();

// The ways are controls too, and up is the same as A here.
hold({ up: 'Space', left: 'A' }, [['left', ['A']], ['up', ['Space', 'Up', 'W']], ['use', ['E']]], []);
now();
same(now([0]), '+ Space');
same(now([0], [0, -1]), '', 'one key, however it is pressed');
same(now([2]), '- Space, + E');
same(now(), '- E');

hold({ left: 'A', right: 'D' }, [['buy', ['B']], ['fire', ['Mouse']], ['hop', ['W', 'Space']], ['use', ['E']]], ['buy']);
same(now(), '');
same(now([0], [0.9, 0]), '+ D, + W');
same(now([0], [0.9, 0]), '', 'a key that stays down is said once');
same(now([15, 7, 2]), '- W, + E, + Mouse');
same(now([3], [0, 1]), '- D, - E, - Mouse, + B');
same(now([9]), 'pause, - B');
same(now([9], [0, 0, 1, 0]), '', 'only some games turn');
state = 16;
same(now([], [0.1, 0.1, 1, -0.5]), 'steer 20 5');
// A menu opens while A is down.
same(now([0]), '+ W');
state = 64;
same(now([0]), '- W');
same(now([0, 13]), '+ MenuDown');
same(now(), '- MenuDown');
same(now([0]), '+ MenuGo');
state = 0;
same(now([0]), '- MenuGo', 'who presses the last button does not hop');
same(now(), '');
same(now([0]), '+ W');
state = 4;
same(now([0]), '- W');
now();
same(now([0]), 'again');
state = 0;
now();
now([0]);
pad = undefined;
said = [];
gamepad(0.1);
same(said, ['- W'], 'a gamepad that is gone lets go');

// A stick says how far, and the arrows of the pad are all the way down. So is a button, but not a trigger.
hold({ left: 'A', right: 'D' }, [['left', ['A']], ['right', ['D']], ['go', ['G', 'PadR2']], ['hop', ['Space']]], []);
pad = undefined;
gamepad(0.1);
leans = {};
same([now([7], [0.3, 0]), leans], ['+ G', { A: 0, D: (0.3 - 0.1) / 0.85, G: 0.5 }]);
same([now([15], [0.3, 0]), leans], ['- G, + D', { A: 0, D: 0, G: 0 }]);
now();
// A gamepad that is gone lets go once, and then the stick on the glass says how far.
pad = undefined;
gamepad(0.1);
leans = {};
gamepad(0.1);
same(leans, {}, 'nothing is said about sticks that are not there');
// The player gives hopping another key and the button X.
const own = [['left', ['A']], ['right', ['D']], ['hop', ['Space']]];
hold({ left: 'A', right: 'D' }, own, [], { left: ['A'], right: ['D'], hop: ['J', 'PadX'] });
same([now([2]), now(), now([0])], ['+ J', '- J', '']);
now();
state = 192;
same(now([3]), '');
now();
same(now([3]), '+ PadY', 'a pause listens to what a control gets');

console.log('ok: a gamepad plays, turns, pauses, chooses and starts again');
