// 计算默认执行时间，规则与 gui.py:get_next_run_time 一致
export function getNextRunTime(now = new Date()) {
  const current = now instanceof Date ? now : new Date(now)
  const today = new Date(current.getFullYear(), current.getMonth(), current.getDate())

  const t0700 = new Date(today)
  t0700.setHours(7, 0, 0, 0)

  const t1130 = new Date(today)
  t1130.setHours(11, 30, 0, 0)

  const t1700 = new Date(today)
  t1700.setHours(17, 0, 0, 0)

  const next0700 = new Date(today)
  next0700.setDate(next0700.getDate() + 1)
  next0700.setHours(7, 0, 0, 0)

  let target
  const nowMs = current.getTime()
  if (nowMs < t0700.getTime()) target = t0700
  else if (nowMs < t1130.getTime()) target = t1130
  else if (nowMs < t1700.getTime()) target = t1700
  else target = next0700

  return formatDateTime(target)
}

// 将 Date 对象格式化为 "YYYY-MM-DD HH:MM:SS" 字符串
export function formatDateTime(date) {
  const yyyy = date.getFullYear()
  const mm = String(date.getMonth() + 1).padStart(2, '0')
  const dd = String(date.getDate()).padStart(2, '0')
  const hh = String(date.getHours()).padStart(2, '0')
  const mi = String(date.getMinutes()).padStart(2, '0')
  const ss = String(date.getSeconds()).padStart(2, '0')
  return `${yyyy}-${mm}-${dd} ${hh}:${mi}:${ss}`
}

// 将 "YYYY-MM-DD HH:MM:SS" 格式的字符串解析为 Date 对象
// @param {string} text - 日期时间字符串
// @returns {Date} 解析后的 Date 对象
// @throws {Error} 格式不合法时抛出异常
export function parseDateTime(text) {
  const normalized = text.replace(/-/g, '/')
  const date = new Date(normalized)
  if (Number.isNaN(date.getTime())) {
    throw new Error('时间格式必须为 YYYY-MM-DD HH:MM:SS')
  }
  return date
}

/**
 * 规范化从本地配置恢复/展示的目标时间。
 *
 * 跨天后配置里残留的 "YYYY-MM-DD HH:MM:SS" 日期仍是昨天，直接沿用会导致
 * 引擎判定目标时间已过期并立即打完所有波次。规则：
 * - 合法且仍在未来的时间原样返回（不修改用户手工设置）；
 * - 空值、格式非法或已过期（<= 当前时间）时回退到 getNextRunTime(now)，
 *   与 gui.py/桌面端默认时间习惯一致（下一个 07:00 / 11:30 / 17:00 / 次日 07:00）。
 *
 * @param {string} text - 配置中的时间字符串
 * @param {Date|number|string} [now] - 当前时间，默认 new Date()
 * @returns {string} 规范化后的 "YYYY-MM-DD HH:MM:SS"
 */
export function normalizeRunTime(text, now = new Date()) {
  const current = now instanceof Date ? now : new Date(now)
  const currentMs = current.getTime()
  if (Number.isNaN(currentMs)) return getNextRunTime()
  const raw = text === undefined || text === null ? '' : String(text).trim()
  if (!raw) return getNextRunTime(current)
  let parsed
  try {
    parsed = parseDateTime(raw)
  } catch {
    return getNextRunTime(current)
  }
  if (parsed.getTime() <= currentMs) return getNextRunTime(current)
  return raw
}

/**
 * 启动前最终守卫：解析目标时间并拒绝已过期的配置。
 * 不在启动时默默改成默认时间，避免用户未察觉目标时间已被改动。
 *
 * @param {string} text - 目标时间字符串
 * @param {Date|number|string} [now] - 当前时间，默认 new Date()
 * @returns {Date} 合法的未来目标时间
 * @throws {Error} 目标时间已过期时抛出「目标时间已过期，请重新设置」
 */
export function validateRunTime(text, now = new Date()) {
  const parsed = parseDateTime(text)
  const current = now instanceof Date ? now : new Date(now)
  const currentMs = current.getTime()
  if (!Number.isNaN(currentMs) && parsed.getTime() <= currentMs) {
    throw new Error('目标时间已过期，请重新设置')
  }
  return parsed
}
