'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { testPort, misbehaveIdle, stallPassed } = require('./checks');

test('только явный тестовый порт', () => {
  for (const arg of [undefined, '', '0', '-1', '1.2', '1e3', '25565', '025565', '65536']) {
    assert.throws(() => testPort(arg), /порт/);
  }
  assert.equal(testPort('25567'), 25567);
});

test('выгрузка требует подтверждения в списке на диске', () => {
  const active = 'Загружено (1): hello 0.1.0\n';
  const idle = 'На диске, не загружено: other, misbehave, third';
  assert.ok(misbehaveIdle(active + idle));
  assert.ok(misbehaveIdle('Загружено (0): нет\n' + idle));
  for (const reply of ['', 'На это у тебя нет прав', active, idle, active + idle.replace('misbehave', 'misbehave2'),
    'Загружено (2): hello 0.1.0, misbehave 1.2.3\n' + idle]) {
    assert.equal(misbehaveIdle(reply), false);
  }
});

test('нужны все загрузки и выгрузки и хотя бы один измеренный интервал', () => {
  const pass = (loads, unloads, stamps) => stallPassed(2, loads, unloads, stamps, 0, 3000);
  assert.ok(pass(2, 2, [1000, 2000]));
  assert.equal(pass(1, 2, [1000, 2000]), false);
  assert.equal(pass(2, 1, [1000, 2000]), false);
  assert.equal(pass(2, 2, []), false);
  assert.equal(pass(2, 2, [1500]), false);
});

test('пауза больше двух секунд в начале, середине или конце замера', () => {
  const pass = stamps => stallPassed(2, 2, 2, stamps, 0, 5000);
  assert.ok(pass([2000, 3000]));
  for (const stamps of [[2001, 3000], [1000, 3001], [1000, 2999]]) {
    assert.equal(pass(stamps), false);
  }
});
