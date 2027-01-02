import test from 'node:test'
import assert from 'node:assert/strict'
import {
  formatDateTime,
  getNextRunTime,
  normalizeRunTime,
  parseDateTime,
  validateRunTime
} from '../src/utils/time.js'

test('getNextRunTime 按 07:00/11:30/17:00/次日 07:00 取下一个默认时间', () => {
  assert.equal(getNextRunTime(new Date(2027, 0, 2, 6, 59, 59)), '2027-01-02 07:00:00')
  assert.equal(getNextRunTime(new Date(2027, 0, 2, 7, 0, 0)), '2027-01-02 11:30:00')
  assert.equal(getNextRunTime(new Date(2027, 0, 2, 11, 30, 0)), '2027-01-02 17:00:00')
  assert.equal(getNextRunTime(new Date(2027, 0, 2, 17, 0, 0)), '2027-01-03 07:00:00')
  assert.equal(getNextRunTime(new Date(2027, 0, 2, 22, 0, 0)), '2027-01-03 07:00:00')
})

test('跨天残留 runTime 被规范化到未来的默认时间', () => {
  const now = new Date(2027, 0, 2, 14, 13, 46)
  // 复现 2027-01-02 14:13:46 运行但配置仍是昨天 14:14:00 的场景
  const normalized = normalizeRunTime('2027-01-01 14:14:00', now)
  assert.equal(normalized, '2027-01-02 17:00:00')
  assert.ok(parseDateTime(normalized).getTime() > now.getTime())

  // 跨天的 07:00 在傍晚运行应滚动到次日 07:00
  assert.equal(
    normalizeRunTime('2027-01-01 07:00:00', new Date(2027, 0, 2, 18, 0, 0)),
    '2027-01-03 07:00:00'
  )
  // 空值/非法格式回退到默认时间，不抛异常
  assert.equal(normalizeRunTime('', now), '2027-01-02 17:00:00')
  assert.equal(normalizeRunTime('not-a-time', now), '2027-01-02 17:00:00')
  assert.equal(normalizeRunTime(undefined, now), '2027-01-02 17:00:00')
})

test('正常未来目标时间不被改动，恰好等于当前时间视为过期', () => {
  const now = new Date(2027, 0, 2, 14, 13, 46)
  assert.equal(normalizeRunTime('2027-01-02 14:14:00', now), '2027-01-02 14:14:00')
  assert.equal(normalizeRunTime('2027-01-05 09:00:00', now), '2027-01-05 09:00:00')
  // <= 当前时间视为已过期，回退到下一个默认窗口
  assert.equal(normalizeRunTime('2027-01-02 14:13:46', now), '2027-01-02 17:00:00')
})

test('启动前最终守卫拒绝已过期目标时间，合法未来时间通过', () => {
  const now = new Date(2027, 0, 2, 14, 13, 46)
  const valid = validateRunTime('2027-01-02 14:14:00', now)
  assert.equal(valid.getTime(), parseDateTime('2027-01-02 14:14:00').getTime())

  assert.throws(
    () => validateRunTime('2027-01-01 14:14:00', now),
    (error) => error instanceof Error && error.message === '目标时间已过期，请重新设置'
  )
  assert.throws(
    () => validateRunTime('2027-01-02 14:13:46', now),
    /目标时间已过期，请重新设置/
  )
  assert.throws(() => validateRunTime('bad', now), /时间格式必须为 YYYY-MM-DD HH:MM:SS/)
})

test('formatDateTime 与 parseDateTime 往返一致', () => {
  const date = new Date(2027, 0, 2, 7, 5, 9)
  assert.equal(formatDateTime(date), '2027-01-02 07:05:09')
  assert.equal(parseDateTime('2027-01-02 07:05:09').getTime(), date.getTime())
})
