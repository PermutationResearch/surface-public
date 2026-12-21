import test from 'node:test';
import assert from 'node:assert/strict';
import {observation,leader} from '../public/performance.mjs';
test('invalid retention and missing samples are rejected',()=>{
  for(const args of [[0,10],[1,101],[1,-1],[1,NaN],[1.2,0]]) assert.throws(()=>observation(...args));
  assert.equal(observation(1,0).retention,0);
});
test('only comparable drafts compete and ties favor more views',()=>{
  const rows=[{task:'title',performance:observation(450,30)},{task:'reply',performance:observation(850,99)},{task:'title'}];
  assert.equal(leader(rows,'title'),null);
  rows.push({task:'title',draft:'quote',performance:observation(10,31)});
  assert.equal(leader(rows,'title').draft,'quote');
  rows.push({task:'title',draft:'winner',performance:observation(20,31)});
  assert.equal(leader(rows,'title').draft,'winner');
});
