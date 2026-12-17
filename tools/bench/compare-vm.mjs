import {readFileSync} from 'node:fs';
import assert from 'node:assert/strict';
import init, {compareVm, compareVmFallback, wasmCompiles} from '../../out/ez_bench.mjs';

await init({module_or_path: readFileSync('out/ez_bench_bg.wasm')});
for (const name of ['many_small', 'full_screen_alpha', 'changing_costumes', 'image_sequence', 'shapes', 'compute']) {
  const count = await compareVm(readFileSync(`workloads/${name}.1z`), false);
  assert(count > 0, name);
  console.log(name, count);
}

// 絵を切り替えるだけの題材は、繰り返しもなく命令も少ないので変換しない。
for (const name of ['changing_costumes', 'image_sequence']) {
  assert.equal(await wasmCompiles(readFileSync(`workloads/${name}.1z`), false), false, name);
}
for (const name of ['many_small', 'full_screen_alpha', 'shapes', 'compute']) {
  assert.equal(await wasmCompiles(readFileSync(`workloads/${name}.1z`), false), true, name);
}

let id = 0;
const num = value => ({op:'num', value});
const text = value => ({op:'text', value});
const bool = value => ({op:'bool', value});
const clock = value => ({op:'clock', clock:value});
const arg = name => ({op:'arg', name});
const place = (variable, index) => index === undefined
  ? {var:variable}
  : {var:variable, index};
const read = (variable, index) => ({op:'read', place:place(variable, index)});
const binary = (kind, a, b) => ({op:'binary', kind, a, b});
const math = (kind, a) => ({op:'math', kind, a});
const not = a => ({op:'not', a});
const join = (a, b) => binary('join', a, b);
const listLength = list => ({op:'list_length', list});
const block = stmt => ({id:++id, ...stmt});
const assign = (to, how, value) => block({op:'assign', to, how, value});
const set = (variable, value, index) => assign(place(variable, index), 'set', value);
const addTo = (variable, value, index) => assign(place(variable, index), 'add', value);
const push = (list, value) => block({op:'push', list, value});
const clear = list => block({op:'clear', list});
const if_ = (cond, then, otherwise=[]) => block({op:'if', cond, then, else:otherwise});
const repeat = (times, body) => block({op:'repeat', times, body});
const repeatUntil = (cond, body) => block({op:'repeat_until', cond, body});
const call = (fn, args=[], outputs=[]) => block({op:'call', function:fn, args, outputs});
const output = (variable, index) => ({to:place(variable, index), how:'set'});
const ret = () => block({op:'return'});
const drawCostume = (x, costume) => block({op:'builtin', builtin:'queue',
  args:[x, num(0), num(90), num(100), text(costume), bool(true), bool(true)]});
const draw = x => drawCostume(x, 'a');
const project = (vars, functions, initBlocks, frame) => ({
  format:1, name:'wasm照合', stage:{width:480,height:360,fps:60},
  timeline:{bpm:120,offset:0,end:20,music:null,sync:[],sections:[],lyrics:[]},
  costumes:[{name:'a',file:'a.png',center:[1,1],size:[2,2]}], sounds:[],
  vars, functions, init:initBlocks, frame,
});
const scalar = name => ({name, kind:'scalar'});
const array = (name, len) => ({name, kind:'array', len});
const list = name => ({name, kind:'list'});
const json = value => new TextEncoder().encode(JSON.stringify(value));

const sec = clock('seconds');
const control = project(
  ['rz','rn','rf','rnan','ru','ifv','ao','fo','v'].map(scalar),
  [
    {name:'inner', params:['x'], outputs:['result'], locals:[], body:[
      if_(binary('gt', arg('x'), num(0)),
        [set('result', binary('mul', arg('x'), num(2)))],
        [set('result', binary('sub', num(0), arg('x')))]),
    ]},
    {name:'outer', params:['x'], outputs:['result'], locals:['tmp'], body:[
      call('inner', [binary('add', arg('x'), num(1))], [output('tmp')]),
      set('result', binary('add', read('tmp'), num(1))),
    ]},
  ],
  [],
  [
    set('rz', num(0)), repeat(num(0), [addTo('rz', num(1))]),
    set('rn', num(0)), repeat(num(-2), [addTo('rn', num(1))]),
    set('rf', num(0)), repeat(num(2.6), [addTo('rf', num(1))]),
    set('rnan', num(0)), repeat(binary('div', num(0), num(0)), [addTo('rnan', num(1))]),
    set('ru', num(0)), repeatUntil(binary('gt', read('ru'), num(2)), [
      addTo('ru', num(1)),
      if_(binary('eq', read('ru'), num(2)), [addTo('ru', num(10))]),
    ]),
    set('ifv', num(0)),
    if_(binary('gt', sec, num(0.5)), [
      if_(binary('lt', sec, num(2)), [set('ifv', num(1))], [set('ifv', num(2))]),
    ], [
      if_(binary('lt', sec, num(0)), [set('ifv', num(3))], [set('ifv', num(4))]),
    ]),
    set('ao', num(0)),
    if_(binary('or',
      binary('and', binary('gt', sec, num(0.5)), binary('lt', sec, num(2))),
      binary('and', binary('gt', sec, num(8)), not(binary('lt', sec, num(9.5))))), [
      set('ao', num(1)),
    ], [
      set('ao', num(2)),
    ]),
    call('outer', [binary('sub', sec, num(1))], [output('fo')]),
    set('v', binary('add', read('fo'), read('ifv'))),
    draw(read('v')),
  ],
);

const data = project(
  [
    scalar('idx'), scalar('n'), scalar('n0'), scalar('mix'), scalar('mixn'), scalar('mixs'),
    scalar('truthv'), scalar('s'), scalar('sout'), scalar('l1'), scalar('lout'), scalar('llen'),
    array('nums', 5), array('vals', 4), list('items'),
  ],
  [],
  [
    set('nums', num(10), num(1)), set('nums', num(20), num(2)),
    set('nums', num(30), num(3)), set('nums', num(40), num(4)),
    set('nums', num(50), num(5)),
    set('vals', text('a'), num(1)), set('vals', bool(true), num(2)),
    set('vals', num(4), num(3)), set('vals', text(''), num(4)),
    push('items', text('initial')),
  ],
  [
    if_(binary('lt', sec, num(1)), [
      set('mix', text('0')),
    ], [
      if_(binary('lt', sec, num(4)), [set('mix', bool(false))], [set('mix', num(2.5))]),
    ]),
    set('truthv', num(0)),
    if_(read('mix'), [set('truthv', num(1))], [set('truthv', num(2))]),
    set('mixn', binary('add', read('mix'), num(1))),
    set('mixs', join(text('x'), read('mix'))),
    set('idx', binary('add', binary('mod', sec, num(4)), num(1))),
    set('nums', binary('add', read('nums', read('idx')), num(0.25)), read('idx')),
    set('n', read('nums', read('idx'))),
    set('n0', read('nums', num(0))),
    set('vals', read('mix'), read('idx')),
    set('s', read('vals', read('idx'))),
    set('sout', read('vals', num(99))),
    clear('items'),
    push('items', read('mix')),
    push('items', read('n')),
    set('items', join(text('x'), read('items', num(2))), num(1)),
    set('l1', read('items', num(1))),
    set('lout', read('items', num(99))),
    set('llen', listLength('items')),
    draw(read('n')),
  ],
);

const edge = project(
  ['z','nz','nanv','nanmix','infv','ninf','infman','invneg','zeroadd','big',
   'modsmall','modbig','modneg1','modneg2','modfrac','modzero','modinf','out'].map(scalar),
  [],
  [],
  [
    set('z', binary('mul', sec, num(0))),
    set('nz', binary('mul', read('z'), num(-1))),
    set('nanv', binary('div', read('z'), read('z'))),
    set('nanmix', binary('add', read('nanv'), num(1))),
    set('infv', binary('div', binary('add', read('z'), num(1)), read('z'))),
    set('ninf', binary('div', binary('sub', read('z'), num(1)), read('z'))),
    set('infman', binary('sub', read('infv'), read('infv'))),
    set('invneg', binary('div', num(1), read('nz'))),
    set('zeroadd', binary('add', read('nz'), num(0))),
    set('big', binary('add', num(4294967296), num(3))),
    set('modsmall', binary('mod', num(5), num(3))),
    set('modbig', binary('mod', read('big'), num(4294967297))),
    set('modneg1', binary('mod', num(-5), num(3))),
    set('modneg2', binary('mod', num(5), num(-3))),
    set('modfrac', binary('mod', num(-5.5), num(2.25))),
    set('modzero', binary('mod', num(5), read('z'))),
    set('modinf', binary('mod', read('infv'), num(3))),
    set('out', binary('add',
      binary('add', read('nanmix'), read('modsmall')),
      binary('add', read('modbig'), read('modfrac')))),
    draw(read('out')),
  ],
);

const counterReuse = project(
  [scalar('x'),scalar('y'),scalar('z')],
  [],
  [set('x',num(1)),set('y',num(2))],
  [
    repeat(num(3),[]),
    set('z',binary('lt',
      binary('add',read('x'),read('x')),
      binary('div',num(0),num(0)))),
    draw(read('z')),
  ],
);

const boolParam = project(
  [scalar('out')],
  [
    {name:'boolParam', params:['p'], outputs:['result'], locals:[], body:[
      set('result',join(text(''),arg('p'))),
    ]},
  ],
  [],
  [
    call('boolParam',[bool(true)],[output('out')]),
    draw(num(0)),
  ],
);

const modZero = project(
  [scalar('z'),scalar('m')],
  [],
  [],
  [
    set('z',binary('mul',sec,num(0))),
    set('m',binary('mod',num(5),read('z'))),
    draw(read('m')),
  ],
);

for (const [name, value] of Object.entries({control, data, edge, counterReuse, boolParam, modZero})) {
  const count = await compareVm(json(value), true);
  assert(count > 0, name);
  console.log(name, count);
}

const stepLimit = project(
  [scalar('n'), list('items')],
  [],
  [clear('items')],
  [
    set('n', num(0)),
    draw(num(0)),
    repeat(num(100), [
      addTo('n', num(1)),
      push('items', read('n')),
      draw(read('n')),
    ]),
  ],
);
assert(await compareVmFallback(json(stepLimit), true, 25, 0) > 0);
console.log('step_limit', 'ok');

const failMiddle = project(
  [scalar('n'), list('items')],
  [],
  [],
  [
    set('n', num(1)),
    drawCostume(read('n'), 'missing'),
    push('items', read('n')),
    set('n', num(2)),
    draw(read('n')),
    push('items', read('n')),
  ],
);
assert(await compareVmFallback(json(failMiddle), true, 0, 2) > 0);
console.log('fail_middle', 'ok');
