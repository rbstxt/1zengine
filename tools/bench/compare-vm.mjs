import {readFileSync} from 'node:fs';
import assert from 'node:assert/strict';
import init, {compareVm} from '../../out/ez_bench.mjs';

await init({module_or_path: readFileSync('out/ez_bench_bg.wasm')});
for (const name of ['many_small', 'full_screen_alpha', 'changing_costumes', 'image_sequence', 'shapes', 'compute']) {
  const count = await compareVm(readFileSync(`workloads/${name}.1z`), false);
  assert(count > 0, name);
  console.log(name, count);
}

let id = 0;
const num = value => ({op:'num', value});
const text = value => ({op:'text', value});
const read = (variable, index) => ({op:'read', place:{var:variable, index}});
const binary = (kind, a, b) => ({op:'binary', kind, a, b});
const set = value => ({id:++id, op:'assign', to:{var:'v'}, how:'set', value});
const call = functionName => ({id:++id, op:'call', function:functionName, args:[]});
const draw = x => ({id:++id, op:'builtin', builtin:'queue',
  args:[x, num(0), num(90), num(100), text('a'), num(1)]});
const project = {
  format:1, name:'境界値', stage:{width:480,height:360,fps:60},
  timeline:{bpm:120,offset:0,end:20,music:null,sync:[],sections:[],lyrics:[]},
  costumes:[{name:'a',file:'a.png',center:[1,1],size:[2,2]}], sounds:[],
  vars:[{name:'v',kind:'scalar'},{name:'items',kind:'list'}],
  init:[{id:++id, op:'clear',list:'items'}],
  functions:[
    {name:'outer',params:[],body:[call('inner'),draw(read('v'))]},
    {name:'inner',params:[],body:[set(text(' 12 ')),draw(read('v')),
      {id:++id,op:'return'},set(num(99))]},
  ],
  frame:[set(num(3)),call('outer'),draw(read('items',num(1))),
    {id:++id,op:'push',list:'items',value:text('5')},draw(read('items',num(2))),
    set({op:'clock',clock:'seconds'}),
    draw(binary('mod',binary('sub',read('v'),num(10)),num(3))),
    draw(binary('add',binary('div',read('v'),num(0)),num(1))),
    draw(binary('mul',read('v'),num(-1))),
    {id:++id,op:'repeat_until',cond:binary('gt',read('v'),num(2)),
      body:[set(binary('add',read('v'),num(1)))]},
    draw(read('v')), {id:++id,op:'return'},draw(num(99))],
};
assert(await compareVm(new TextEncoder().encode(JSON.stringify(project)), true) > 0);
