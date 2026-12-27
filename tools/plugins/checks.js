'use strict';

// Не даём клиенту выбрать обычный игровой порт при ошибке в аргументах.
function testPort(arg) {
  const port = Number(arg);
  if (!/^\d+$/.test(arg) || port < 1 || port > 65535 || port === 25565) {
    throw new Error('Укажите порт тестового сервера (1–65535, кроме 25565)');
  }
  return port;
}

// /plugman list может прийти одним сообщением или несколькими строками.
// Молчание сервера и ошибка прав не подтверждают выгрузку.
function misbehaveIdle(reply) {
  const loaded = /^Загружено \(\d+\): (.+)$/m.exec(reply);
  const idle = /^На диске, не загружено: (.+)$/m.exec(reply);
  return Boolean(loaded && idle && idle[1].split(', ').includes('misbehave') &&
    !loaded[1].split(', ').some(item => item.split(' ')[0] === 'misbehave'));
}

function stallPassed(cycles, loaded, unloaded, stamps, start, end) {
  if (loaded !== cycles || unloaded !== cycles || stamps.length < 2) return false;
  // Пакет ожидается каждую секунду. Учитываем и паузы на краях замера.
  const times = [start, ...stamps, end];
  return times.slice(1).every((time, i) => time >= times[i] && time - times[i] <= 2000);
}

module.exports = { testPort, misbehaveIdle, stallPassed };
