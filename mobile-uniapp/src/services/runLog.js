// 抢券运行日志：采集、脱敏、本地持久化与上传编排。
// 与 desktop-rs/src/run_log.rs 的 schema_version=1 对齐，平台固定为 miniapp。
// 一个 RunLogSession 只属于一次抢券任务（一个 run_id），数据全部来自引擎真实结构，
// 不从 UI 文本解析，也不混入每日签到、登录、实时统计日志。

import { APP_VERSION } from './constants.js'
import { getClientId, uploadRunLog } from './statsService.js'

export const RUN_LOG_SCHEMA_VERSION = 1
export const RUN_LOG_PLATFORM = 'miniapp'
export const MAX_RUN_LOGS = 20
export const RUN_LOGS_DIR_NAME = 'run_logs'
export const MAX_EVENT_MESSAGE_CHARS = 500
export const MAX_RUN_LOG_EVENTS = 1000
const MAX_GENERIC_STRING_CHARS = 1024
const MAX_PREWARM_ERROR_CHARS = 300
const MAX_RESPONSE_DATE_CHARS = 64
export const REDACTED = '[REDACTED]'
export const REDACTED_PHONE = '[REDACTED_PHONE]'
const STORAGE_KEY = 'auto_ticket_run_logs'

export class RunLogOperationError extends Error {
  constructor(code, message) {
    super(String(message || '运行日志操作失败'))
    this.name = 'RunLogOperationError'
    this.code = code
  }
}

// ==================== 基础工具 ====================

export function charLength(value) {
  return Array.from(String(value === undefined || value === null ? '' : value)).length
}

export function limitChars(input, maxChars) {
  const chars = Array.from(String(input === undefined || input === null ? '' : input))
  if (chars.length <= maxChars) return chars.join('')
  return `${chars.slice(0, maxChars).join('')}…`
}

function finiteOrNull(value) {
  if (value === null || value === undefined || value === '') return null
  const number = Number(value)
  return Number.isFinite(number) ? number : null
}

function intOrNull(value) {
  const number = finiteOrNull(value)
  return number === null ? null : Math.trunc(number)
}

function nowIso(unixMs = Date.now()) {
  return new Date(unixMs).toISOString()
}

export function newRunId() {
  try {
    if (typeof globalThis !== 'undefined' && globalThis.crypto &&
        typeof globalThis.crypto.randomUUID === 'function') {
      return globalThis.crypto.randomUUID().toLowerCase()
    }
  } catch {
    // 回退到手动生成
  }
  return 'xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx'.replace(/[xy]/g, (c) => {
    const r = (Math.random() * 16) | 0
    const v = c === 'x' ? r : (r & 0x3) | 0x8
    return v.toString(16)
  })
}

export function formatTargetServerTime(unixMs) {
  const ms = Number(unixMs)
  if (!Number.isFinite(ms)) return null
  const date = new Date(ms)
  const pad = (value, width = 2) => String(value).padStart(width, '0')
  const offsetMinutes = -date.getTimezoneOffset()
  const sign = offsetMinutes >= 0 ? '+' : '-'
  const abs = Math.abs(offsetMinutes)
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}` +
    `T${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}` +
    `.${pad(date.getMilliseconds(), 3)}${sign}${pad(Math.floor(abs / 60))}:${pad(abs % 60)}`
}

export function targetServerTimeFromMs(unixMs) {
  const ms = finiteOrNull(unixMs)
  if (ms === null) return null
  return { iso: formatTargetServerTime(ms), unixMs: Math.trunc(ms) }
}

function normalizeTargetServerTime(input) {
  if (input === null || input === undefined) return { iso: null, unixMs: null }
  if (typeof input === 'number') return targetServerTimeFromMs(input) || { iso: null, unixMs: null }
  if (typeof input === 'string') {
    return { iso: input, unixMs: null }
  }
  if (typeof input === 'object') {
    const rawMs = input.unixMs !== undefined ? input.unixMs : input.unix_ms
    const unixMs = intOrNull(rawMs)
    const rawIso = input.iso || input.target_server_time || null
    const iso = rawIso || (unixMs !== null ? formatTargetServerTime(unixMs) : null)
    return { iso: iso ? String(iso) : null, unixMs }
  }
  return { iso: null, unixMs: null }
}

export function validRunId(runId) {
  return typeof runId === 'string' &&
    runId.length > 0 &&
    runId.length <= 64 &&
    /^[A-Za-z0-9_-]+$/.test(runId)
}

function sanitizeClientId(value) {
  if (value === null || value === undefined) return ''
  return String(value)
    .split('')
    .filter((c) => /[A-Za-z0-9_-]/.test(c))
    .slice(0, 64)
    .join('')
}

// ==================== 脱敏 ====================

export const FORBIDDEN_KEYS = Object.freeze([
  'raw_response',
  'account_id',
  'request_id',
  'requestid',
  'login_name',
  'loginname',
  'user_id',
  'userid',
  'ses_id',
  'sesid',
  'password',
  'passwd',
  'pwd',
  'phone',
  'mobile',
  'real_name',
  'sensitive_name',
  'name',
  'sms_code',
  'smscode',
  'token',
  'access_token',
  'refresh_token',
  'authorization',
  'cookie',
  'session',
  'session_key',
  'secret',
  'private_key',
  'sign',
  'dec_key',
  'key'
])

function isForbiddenKey(key) {
  const lower = String(key || '').trim().toLowerCase()
  return FORBIDDEN_KEYS.some((forbidden) => forbidden === lower)
}

function stringLimitForKey(key) {
  switch (key) {
    case 'message':
    case 'error':
    case 'business_msg':
      return MAX_EVENT_MESSAGE_CHARS
    case 'prewarm_error':
      return MAX_PREWARM_ERROR_CHARS
    case 'response_date':
      return MAX_RESPONSE_DATE_CHARS
    case 'business_code':
    case 'breaker_reason':
      return 64
    case 'level':
      return 16
    case 'source':
      return 32
    case 'type':
      return 32
    default:
      return MAX_GENERIC_STRING_CHARS
  }
}

const SENSITIVE_KV_PATTERN = String.raw`["']?\b(request_id|requestid|raw_response|account_id|login_name|loginname|user_id|userid|ses_id|sesid|password|passwd|pwd|sms_code|smscode|token|access_token|refresh_token|authorization|real_name|sensitive_name|phone|mobile|name|sign|dec_key|session_key|key)\b["']?\s*[=:]\s*("[^"]*"|'[^']*'|[^\s,;}\]&]+)`
const SENSITIVE_KV_RE = new RegExp(SENSITIVE_KV_PATTERN, 'gi')
const BEARER_RE = /\bBearer\s+[A-Za-z0-9._~+/=-]+/gi

function isAsciiDigit(ch) {
  return ch >= '0' && ch <= '9'
}

function redactPhoneNumbers(input) {
  const chars = Array.from(String(input))
  const len = chars.length
  let out = ''
  let index = 0
  while (index < len) {
    if (
      chars[index] === '1' &&
      index + 11 <= len &&
      chars[index + 1] >= '3' && chars[index + 1] <= '9' &&
      [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10].every((offset) => isAsciiDigit(chars[index + offset]))
    ) {
      const nextIsDigit = index + 11 < len && isAsciiDigit(chars[index + 11])
      const prevIsDigit = index > 0 && isAsciiDigit(chars[index - 1])
      const hasCountryPrefix = !prevIsDigit || (
        index >= 2 &&
        chars[index - 2] === '8' &&
        chars[index - 1] === '6' &&
        (index === 2 || !isAsciiDigit(chars[index - 3]) || chars[index - 3] === '+')
      )
      if (!nextIsDigit && hasCountryPrefix) {
        out += REDACTED_PHONE
        index += 11
        continue
      }
    }
    out += chars[index]
    index += 1
  }
  return out
}

export class Sanitizer {
  constructor(literals = []) {
    const list = []
    for (const raw of Array.isArray(literals) ? literals : []) {
      const value = String(raw === undefined || raw === null ? '' : raw).trim()
      if (charLength(value) >= 3 && !list.includes(value)) list.push(value)
    }
    list.sort((left, right) => charLength(right) - charLength(left))
    this.literals = list
  }

  sanitizeText(input) {
    let out = String(input === undefined || input === null ? '' : input)
    out = out.replace(SENSITIVE_KV_RE, (match, key, value) => (
      // 已脱敏的值保持原样，保证 finish -> 保存 -> 上传多次脱敏幂等
      String(value || '').startsWith('[REDACTED') ? match : `${key}=${REDACTED}`
    ))
    out = out.replace(BEARER_RE, `Bearer ${REDACTED}`)
    out = redactPhoneNumbers(out)
    for (const literal of this.literals) {
      if (out.includes(literal)) out = out.split(literal).join(REDACTED)
    }
    out = redactPhoneNumbers(out)
    return out
  }

  text(input, maxChars) {
    return limitChars(this.sanitizeText(input), maxChars)
  }
}

function sanitizeValue(value, sanitizer) {
  if (Array.isArray(value)) {
    return value.map((item) => sanitizeValue(item, sanitizer))
  }
  if (value && typeof value === 'object') {
    const out = {}
    for (const key of Object.keys(value)) {
      if (isForbiddenKey(key)) {
        out[key] = REDACTED
        continue
      }
      const child = value[key]
      if (child === undefined) {
        out[key] = null
      } else if (typeof child === 'string') {
        out[key] = sanitizer.text(child, stringLimitForKey(key))
      } else {
        out[key] = sanitizeValue(child, sanitizer)
      }
    }
    return out
  }
  if (typeof value === 'string') {
    return sanitizer.text(value, MAX_GENERIC_STRING_CHARS)
  }
  return value
}

/** 对完整运行日志对象做兜底脱敏（本地保存与上传前都会再次调用） */
export function sanitizeRecordValue(value, literals = []) {
  return sanitizeValue(value, new Sanitizer(literals))
}

function nullableSanitizedText(sanitizer, value, maxChars) {
  if (value === null || value === undefined) return null
  const text = String(value)
  if (text === '') return null
  return sanitizer.text(text, maxChars)
}

function emptyClock() {
  return {
    source: null,
    offset_ms: null,
    min_rtt_ms: null,
    confidence_ms: null,
    probe_success_count: null
  }
}

function emptyConnection() {
  return {
    prewarm_success: null,
    prewarm_error: null
  }
}

function pickField(object, camel, snake) {
  if (!object || typeof object !== 'object') return undefined
  if (object[camel] !== undefined) return object[camel]
  return object[snake]
}

/** 将引擎真实校时信息转换为 schema 字段；缺失/非有限值一律 null */
export function clockFromInfo(info) {
  if (!info || typeof info !== 'object') return emptyClock()
  const rawSource = pickField(info, 'source', 'source')
  const source = rawSource === null || rawSource === undefined || rawSource === ''
    ? null
    : String(rawSource)
  const fallback = source === 'local_fallback'
  const offsetRaw = pickField(info, 'offsetMs', 'offset_ms')
  const minRttRaw = pickField(info, 'minRttMs', 'min_rtt_ms')
  const confidenceRaw = pickField(info, 'confidenceMs', 'confidence_ms')
  const probeRaw = pickField(info, 'probeSuccessCount', 'probe_success_count')
  return {
    source,
    offset_ms: fallback ? null : finiteOrNull(offsetRaw),
    min_rtt_ms: fallback ? null : finiteOrNull(minRttRaw),
    confidence_ms: finiteOrNull(confidenceRaw),
    probe_success_count: intOrNull(probeRaw)
  }
}

function normalizeConfig(config = {}) {
  const source = config && typeof config === 'object' ? config : {}
  const exchangeRaw = pickField(source, 'exchangeId', 'exchange_id')
  const runCountRaw = pickField(source, 'runCount', 'run_count')
  const intervalRaw = pickField(source, 'intervalMs', 'interval_ms')
  const waveRaw = pickField(source, 'waveMode', 'wave_mode')
  return {
    exchange_id: exchangeRaw === null || exchangeRaw === undefined ? null : String(exchangeRaw),
    run_count: intOrNull(runCountRaw),
    interval_ms: intOrNull(intervalRaw),
    wave_mode: waveRaw === null || waveRaw === undefined ? null : String(waveRaw)
  }
}

function buildSummaryData(summary, sanitizer) {
  if (!summary || typeof summary !== 'object') {
    return {
      planned_shots: null,
      sent_shots: null,
      cancelled_shots: null,
      success_count: null,
      breaker_reason: null,
      cancelled_by_caller: false
    }
  }
  const breakerRaw = pickField(summary, 'breakerReason', 'breaker_reason')
  return {
    planned_shots: intOrNull(pickField(summary, 'plannedShots', 'planned_shots')),
    sent_shots: intOrNull(pickField(summary, 'sentShots', 'sent_shots')),
    cancelled_shots: intOrNull(pickField(summary, 'cancelledShots', 'cancelled_shots')),
    success_count: intOrNull(pickField(summary, 'successCount', 'success_count')),
    breaker_reason: breakerRaw === null || breakerRaw === undefined || String(breakerRaw) === ''
      ? null
      : sanitizer.text(String(breakerRaw), 64),
    cancelled_by_caller: pickField(summary, 'cancelledByCaller', 'cancelled_by_caller') === true
  }
}

// ==================== 单任务采集会话 ====================

export class RunLogSession {
  constructor(options = {}) {
    const nowProvider = typeof options.now === 'function' ? options.now : () => Date.now()
    const firstNowRaw = Number(nowProvider())
    const firstNow = Number.isFinite(firstNowRaw) ? Math.trunc(firstNowRaw) : Date.now()
    const target = normalizeTargetServerTime(
      options.targetServerTime !== undefined ? options.targetServerTime : options.target_server_time
    )
    const clientId = sanitizeClientId(
      options.clientId !== undefined ? options.clientId : options.client_id
    )
    this._now = nowProvider
    this.sanitizer = new Sanitizer(options.sensitiveLiterals || options.sensitive_literals || [])
    const rawRunId = options.runId !== undefined ? options.runId : options.run_id
    const appVersion = options.appVersion !== undefined ? options.appVersion : options.app_version
    const platform = options.platform
    this.record = {
      schema_version: RUN_LOG_SCHEMA_VERSION,
      run_id: rawRunId ? String(rawRunId) : newRunId(),
      app_version: appVersion ? String(appVersion) : APP_VERSION,
      platform: platform ? String(platform) : RUN_LOG_PLATFORM,
      started_at: nowIso(firstNow),
      started_at_unix_ms: firstNow,
      finished_at: null,
      finished_at_unix_ms: null,
      target_server_time: target.iso,
      target_server_time_unix_ms: target.unixMs,
      client_id: clientId || null,
      config: normalizeConfig(options.config),
      clock: emptyClock(),
      connection: emptyConnection(),
      summary: null,
      shots: [],
      events: []
    }
  }

  get runId() {
    return this.record.run_id
  }

  _timeNow() {
    const value = Number(this._now())
    return Number.isFinite(value) ? Math.trunc(value) : Date.now()
  }

  /**
   * 写入一枪真实诊断。只映射白名单字段，accountId / requestId / rawResponse
   * 等账号标识与原始报文在采集时即丢弃，不进入记录。
   */
  recordShot(diagnostic = {}) {
    const d = diagnostic && typeof diagnostic === 'object' ? diagnostic : {}
    const shotIndex = intOrNull(pickField(d, 'shotIndex', 'shot_index'))
    const planned = intOrNull(pickField(d, 'plannedLaunchUnixMs', 'planned_launch_unix_ms'))
    const actual = intOrNull(pickField(d, 'actualLaunchUnixMs', 'actual_launch_unix_ms'))
    const estimated = intOrNull(pickField(
      d,
      'estimatedServerArrivalUnixMs',
      'estimated_server_arrival_unix_ms'
    ))
    const rttRaw = pickField(d, 'rttMs', 'rtt_ms')
    const rtt = rttRaw === null || rttRaw === undefined ? null : finiteOrNull(rttRaw)
    const outcomeRaw = d.outcome
    const outcome = outcomeRaw && typeof outcomeRaw === 'object' ? outcomeRaw : null
    // 未发送就被取消的枪没有真实发射时刻，不能把取消时的服务器时间当作实际发射时间
    const cancelledBeforeSend = Boolean(outcome && outcome.kind === 'cancelled_before_send')
    const trippedRaw = pickField(d, 'circuitBreakerTripped', 'circuit_breaker_tripped')
    this.record.shots.push({
      shot_index: shotIndex,
      planned_launch_unix_ms: planned,
      actual_launch_unix_ms: cancelledBeforeSend ? null : actual,
      estimated_server_arrival_unix_ms: estimated,
      rtt_ms: rtt,
      response_date: nullableSanitizedText(
        this.sanitizer,
        pickField(d, 'responseDate', 'response_date'),
        MAX_RESPONSE_DATE_CHARS
      ),
      business_code: nullableSanitizedText(
        this.sanitizer,
        pickField(d, 'businessCode', 'business_code'),
        64
      ),
      business_msg: nullableSanitizedText(
        this.sanitizer,
        pickField(d, 'businessMsg', 'business_msg'),
        MAX_EVENT_MESSAGE_CHARS
      ),
      outcome,
      circuit_breaker_tripped: trippedRaw === true,
      error: nullableSanitizedText(this.sanitizer, d.error, MAX_EVENT_MESSAGE_CHARS)
    })
  }

  recordEvent(level, eventType, message) {
    if (this.record.events.length >= MAX_RUN_LOG_EVENTS) return
    const unixMs = this._timeNow()
    const typeText = eventType === undefined || eventType === null ? '' : String(eventType).trim()
    this.record.events.push({
      timestamp: nowIso(unixMs),
      timestamp_unix_ms: unixMs,
      level: this.sanitizer.text(level || 'info', 16),
      type: this.sanitizer.text(typeText === '' ? 'engine' : typeText, 32),
      message: this.sanitizer.text(message === undefined || message === null ? '' : message, MAX_EVENT_MESSAGE_CHARS)
    })
  }

  recordEngineLog(log = {}) {
    const source = log && typeof log === 'object' ? log : {}
    const stage = source.stage === undefined || source.stage === null ? '' : String(source.stage).trim()
    this.recordEvent(source.level || 'info', stage === '' ? 'engine' : stage, source.message || '')
  }

  recordCircuitOpen(reason, message) {
    const reasonName = reason === undefined || reason === null ? 'unknown' : String(reason)
    this.recordEvent('warn', 'circuit_breaker', `熔断触发 ${reasonName}: ${message || ''}`)
  }

  /** 用引擎返回的真实 summary 结束记录；返回已脱敏的 RunLogRecord JSON 对象 */
  finish(summary = {}) {
    const source = summary && typeof summary === 'object' ? summary : {}
    const unixMs = this._timeNow()
    this.record.finished_at = nowIso(unixMs)
    this.record.finished_at_unix_ms = unixMs
    this.record.clock = clockFromInfo(source.clock)
    const prewarmSuccessRaw = pickField(source, 'prewarmSuccess', 'prewarm_success')
    const prewarmErrorRaw = pickField(source, 'prewarmError', 'prewarm_error')
    this.record.connection = {
      prewarm_success: prewarmSuccessRaw === true ? true : (prewarmSuccessRaw === false ? false : null),
      prewarm_error: prewarmErrorRaw === null || prewarmErrorRaw === undefined || String(prewarmErrorRaw) === ''
        ? null
        : this.sanitizer.text(String(prewarmErrorRaw), MAX_PREWARM_ERROR_CHARS)
    }
    this.record.summary = buildSummaryData(source, this.sanitizer)
    this.record.shots.sort((left, right) => {
      const a = left.shot_index === null ? Number.MAX_SAFE_INTEGER : left.shot_index
      const b = right.shot_index === null ? Number.MAX_SAFE_INTEGER : right.shot_index
      return a - b
    })
    return sanitizeRecordValue(this.record, this.sanitizer.literals)
  }
}

export function createRunLogSession(options = {}) {
  return new RunLogSession(options)
}

// ==================== 摘要视图 ====================

export function runLogSummaryFromEnvelope(envelope) {
  const record = envelope && envelope.record && typeof envelope.record === 'object'
    ? envelope.record
    : {}
  const upload = envelope && envelope.upload && typeof envelope.upload === 'object'
    ? envelope.upload
    : null
  const summary = record.summary && typeof record.summary === 'object' ? record.summary : null
  const config = record.config && typeof record.config === 'object' ? record.config : {}
  return {
    run_id: record.run_id || '',
    schema_version: record.schema_version === undefined ? RUN_LOG_SCHEMA_VERSION : record.schema_version,
    app_version: record.app_version || '',
    platform: record.platform || '',
    started_at: record.started_at || null,
    finished_at: record.finished_at || null,
    target_server_time: record.target_server_time || null,
    exchange_id: config.exchange_id === undefined || config.exchange_id === null ? '' : config.exchange_id,
    run_count: config.run_count === undefined ? null : config.run_count,
    interval_ms: config.interval_ms === undefined ? null : config.interval_ms,
    wave_mode: config.wave_mode === undefined || config.wave_mode === null ? '' : config.wave_mode,
    planned_shots: summary ? (summary.planned_shots === undefined ? null : summary.planned_shots) : null,
    sent_shots: summary ? (summary.sent_shots === undefined ? null : summary.sent_shots) : null,
    cancelled_shots: summary ? (summary.cancelled_shots === undefined ? null : summary.cancelled_shots) : null,
    success_count: summary ? (summary.success_count === undefined ? null : summary.success_count) : null,
    breaker_reason: summary ? (summary.breaker_reason === undefined ? null : summary.breaker_reason) : null,
    cancelled_by_caller: summary ? (summary.cancelled_by_caller === undefined ? null : summary.cancelled_by_caller) : null,
    shots_count: Array.isArray(record.shots) ? record.shots.length : 0,
    events_count: Array.isArray(record.events) ? record.events.length : 0,
    clock_source: record.clock && record.clock.source ? record.clock.source : null,
    uploaded: Boolean(upload && upload.upload_id),
    upload_id: upload && upload.upload_id ? upload.upload_id : null,
    uploaded_at: upload && upload.uploaded_at ? upload.uploaded_at : null
  }
}

export function runLogSummaryFromRecord(record, upload = null) {
  return runLogSummaryFromEnvelope({ record, upload })
}

export function getRunLogUploadButtonState({ latest = null, uploading = false, failed = false, error = '' } = {}) {
  if (uploading) {
    return { state: 'uploading', disabled: true, text: '正在上传...' }
  }
  if (!latest) {
    return { state: 'empty', disabled: true, text: '上传本次日志' }
  }
  if (latest.uploaded) {
    return { state: 'uploaded', disabled: true, text: '已上传', uploadId: latest.upload_id || '' }
  }
  if (failed) {
    return { state: 'failed', disabled: false, text: '上传失败，重试', error: error || '' }
  }
  return { state: 'ready', disabled: false, text: '上传本次日志' }
}

// ==================== 本地持久化 ====================

const activeLocks = new Set()

function lockRunId(runId) {
  if (activeLocks.has(runId)) return null
  activeLocks.add(runId)
  return () => {
    activeLocks.delete(runId)
  }
}

export function isRunIdLocked(runId) {
  return activeLocks.has(runId)
}

function getUniApi() {
  try {
    if (typeof uni !== 'undefined') return uni
  } catch {
    // 忽略
  }
  return null
}

function getUserDataPath() {
  const u = getUniApi()
  if (u && u.env && typeof u.env.USER_DATA_PATH === 'string' && u.env.USER_DATA_PATH) {
    return u.env.USER_DATA_PATH.replace(/\/+$/, '')
  }
  try {
    if (typeof wx !== 'undefined' && wx && wx.env &&
        typeof wx.env.USER_DATA_PATH === 'string' && wx.env.USER_DATA_PATH) {
      return wx.env.USER_DATA_PATH.replace(/\/+$/, '')
    }
  } catch {
    // 忽略
  }
  return ''
}

function getFileSystemManager() {
  const u = getUniApi()
  if (u && typeof u.getFileSystemManager === 'function') {
    try {
      return u.getFileSystemManager()
    } catch {
      return null
    }
  }
  try {
    if (typeof wx !== 'undefined' && wx && typeof wx.getFileSystemManager === 'function') {
      return wx.getFileSystemManager()
    }
  } catch {
    // 忽略
  }
  return null
}

function canUseFileBackend() {
  const fsm = getFileSystemManager()
  if (!fsm || !getUserDataPath()) return false
  return ['writeFile', 'readFile', 'rename', 'readdir'].every(
    (method) => typeof fsm[method] === 'function'
  )
}

function runLogsDirPath() {
  const base = getUserDataPath()
  return base ? `${base}/${RUN_LOGS_DIR_NAME}` : ''
}

function runLogFilePath(runId) {
  const dir = runLogsDirPath()
  return dir ? `${dir}/${runId}.json` : ''
}

function fsCall(fsm, method, params = {}) {
  return new Promise((resolve, reject) => {
    let settled = false
    const finish = (callback, value) => {
      if (settled) return
      settled = true
      callback(value)
    }
    try {
      if (!fsm || typeof fsm[method] !== 'function') {
        finish(reject, new Error(`文件接口不支持 ${method}`))
        return
      }
      fsm[method]({
        ...params,
        success: (res) => finish(resolve, res),
        fail: (err) => finish(reject, new Error((err && (err.errMsg || err.message)) || `${method} 失败`))
      })
    } catch (error) {
      finish(reject, error instanceof Error ? error : new Error(String(error)))
    }
  })
}

async function ensureDir(fsm, dirPath) {
  if (!fsm || typeof fsm.mkdir !== 'function') return
  try {
    await fsCall(fsm, 'mkdir', { dirPath, recursive: true })
  } catch {
    // 已存在或当前平台无需显式创建
  }
}

function normalizeEnvelope(value) {
  let envelope = value
  if (typeof envelope === 'string') {
    try {
      envelope = JSON.parse(envelope)
    } catch {
      return null
    }
  }
  if (!envelope || typeof envelope !== 'object' || !envelope.record || typeof envelope.record !== 'object') {
    return null
  }
  const runId = envelope.record.run_id
  if (!validRunId(runId)) return null
  let upload = null
  if (envelope.upload && typeof envelope.upload === 'object') {
    const uploadId = String(envelope.upload.upload_id === undefined || envelope.upload.upload_id === null
      ? ''
      : envelope.upload.upload_id).trim()
    if (uploadId) {
      upload = {
        upload_id: uploadId,
        uploaded_at: String(envelope.upload.uploaded_at === undefined || envelope.upload.uploaded_at === null
          ? ''
          : envelope.upload.uploaded_at)
      }
    }
  }
  return { record: envelope.record, upload }
}

async function writeEnvelopeFile(envelope) {
  if (!canUseFileBackend()) throw new Error('文件存储不可用')
  const fsm = getFileSystemManager()
  const dir = runLogsDirPath()
  const runId = envelope.record.run_id
  await ensureDir(fsm, dir)
  const target = runLogFilePath(runId)
  const tmpPath = `${target}.tmp-${newRunId().replace(/-/g, '')}`
  const data = JSON.stringify(envelope, null, 2)
  try {
    await fsCall(fsm, 'writeFile', { filePath: tmpPath, data, encoding: 'utf8' })
    try {
      await fsCall(fsm, 'rename', { oldPath: tmpPath, newPath: target })
    } catch {
      // 某些平台 rename 不能覆盖已存在文件：先删目标再重命名
      try {
        await fsCall(fsm, 'unlink', { filePath: target })
      } catch {
        // 目标不存在
      }
      await fsCall(fsm, 'rename', { oldPath: tmpPath, newPath: target })
    }
  } catch (error) {
    try {
      await fsCall(fsm, 'unlink', { filePath: tmpPath })
    } catch {
      // 忽略临时文件清理失败
    }
    throw error
  }
  return target
}

async function readEnvelopeFile(runId) {
  if (!canUseFileBackend()) return null
  const fsm = getFileSystemManager()
  const filePath = runLogFilePath(runId)
  try {
    const res = await fsCall(fsm, 'readFile', { filePath, encoding: 'utf8' })
    const text = typeof res === 'string'
      ? res
      : (res && typeof res.data === 'string' ? res.data : '')
    const envelope = normalizeEnvelope(text)
    if (!envelope || envelope.record.run_id !== runId) return null
    return envelope
  } catch {
    return null
  }
}

async function listEnvelopesFile() {
  if (!canUseFileBackend()) return []
  const fsm = getFileSystemManager()
  const dir = runLogsDirPath()
  let names = []
  try {
    const res = await fsCall(fsm, 'readdir', { dirPath: dir })
    if (Array.isArray(res)) names = res
    else if (res && Array.isArray(res.files)) names = res.files
  } catch {
    return []
  }
  const entries = []
  for (const name of names) {
    if (typeof name !== 'string' || !name.endsWith('.json')) continue
    const stem = name.slice(0, -'.json'.length)
    if (!validRunId(stem)) continue
    const envelope = await readEnvelopeFile(stem)
    if (envelope) entries.push({ runId: stem, envelope, backend: 'file' })
  }
  return entries
}

async function storageGetItem(key) {
  const u = getUniApi()
  if (!u) return null
  try {
    if (typeof u.getStorageSync === 'function') {
      const value = u.getStorageSync(key)
      return value === '' || value === undefined ? null : value
    }
    if (typeof u.getStorage === 'function') {
      return await new Promise((resolve) => {
        try {
          u.getStorage({
            key,
            success: (res) => resolve(res && res.data !== undefined ? res.data : null),
            fail: () => resolve(null)
          })
        } catch {
          resolve(null)
        }
      })
    }
  } catch {
    return null
  }
  return null
}

async function storageSetItem(key, value) {
  const u = getUniApi()
  if (!u) throw new Error('本地存储不可用')
  if (typeof u.setStorageSync === 'function') {
    u.setStorageSync(key, value)
    return
  }
  if (typeof u.setStorage === 'function') {
    await new Promise((resolve, reject) => {
      try {
        u.setStorage({
          key,
          data: value,
          success: () => resolve(),
          fail: (err) => reject(new Error((err && err.errMsg) || 'setStorage 失败'))
        })
      } catch (error) {
        reject(error instanceof Error ? error : new Error(String(error)))
      }
    })
    return
  }
  throw new Error('本地存储不可用')
}

async function readStorageMap() {
  const raw = await storageGetItem(STORAGE_KEY)
  if (!raw) return {}
  let source = raw
  if (typeof source === 'string') {
    try {
      source = JSON.parse(source)
    } catch {
      return {}
    }
  }
  if (!source || typeof source !== 'object' || Array.isArray(source)) return {}
  const map = {}
  for (const runId of Object.keys(source)) {
    if (!validRunId(runId)) continue
    const envelope = normalizeEnvelope(source[runId])
    if (envelope && envelope.record.run_id === runId) map[runId] = envelope
  }
  return map
}

async function readEnvelopeStorage(runId) {
  const map = await readStorageMap()
  return map[runId] || null
}

async function writeEnvelopeStorage(envelope) {
  const map = await readStorageMap()
  map[envelope.record.run_id] = envelope
  await storageSetItem(STORAGE_KEY, map)
}

async function deleteEnvelopeStorage(runId) {
  const map = await readStorageMap()
  if (!map[runId]) return false
  delete map[runId]
  try {
    await storageSetItem(STORAGE_KEY, map)
    return true
  } catch {
    return false
  }
}

async function listEnvelopesStorage() {
  const map = await readStorageMap()
  return Object.keys(map).map((runId) => ({
    runId,
    envelope: map[runId],
    backend: 'storage'
  }))
}

async function writeEnvelope(envelope) {
  if (canUseFileBackend()) {
    try {
      const filePath = await writeEnvelopeFile(envelope)
      return { backend: 'file', path: filePath }
    } catch {
      // 文件接口失败时回退 uni.setStorage
    }
  }
  await writeEnvelopeStorage(envelope)
  return { backend: 'storage', path: '' }
}

async function readEnvelope(runId) {
  const fileEnvelope = await readEnvelopeFile(runId)
  if (fileEnvelope) return { envelope: fileEnvelope, backend: 'file' }
  const storageEnvelope = await readEnvelopeStorage(runId)
  if (storageEnvelope) return { envelope: storageEnvelope, backend: 'storage' }
  return null
}

async function listEntries() {
  const byId = new Map()
  const fileEntries = await listEnvelopesFile()
  for (const entry of fileEntries) byId.set(entry.runId, entry)
  const storageEntries = await listEnvelopesStorage()
  for (const entry of storageEntries) {
    if (!byId.has(entry.runId)) byId.set(entry.runId, entry)
  }
  return Array.from(byId.values())
}

function entrySortKey(entry) {
  const record = entry.envelope.record || {}
  const finishedRaw = intOrNull(record.finished_at_unix_ms)
  const startedRaw = intOrNull(record.started_at_unix_ms)
  const finished = finishedRaw !== null ? finishedRaw : (startedRaw !== null ? startedRaw : 0)
  return {
    finished,
    started: startedRaw !== null ? startedRaw : 0,
    runId: String(record.run_id || entry.runId || '')
  }
}

function compareEntriesNewestFirst(left, right) {
  const a = entrySortKey(left)
  const b = entrySortKey(right)
  if (a.finished !== b.finished) return b.finished - a.finished
  if (a.started !== b.started) return b.started - a.started
  if (a.runId === b.runId) return 0
  return a.runId < b.runId ? 1 : -1
}

async function deleteEnvelope(entry) {
  let removed = false
  if (canUseFileBackend()) {
    try {
      const fsm = getFileSystemManager()
      const filePath = runLogFilePath(entry.runId)
      if (filePath) {
        await fsCall(fsm, 'unlink', { filePath })
        removed = true
      }
    } catch {
      // 文件可能不存在
    }
  }
  try {
    if (await deleteEnvelopeStorage(entry.runId)) removed = true
  } catch {
    // 忽略
  }
  return removed
}

/**
 * 保存一条运行日志（本地保存前再次脱敏），原子写入 run_logs/<run_id>.json，
 * 文件接口不可用时回退 uni.setStorage。保存后清理旧记录（最多保留最近 20 条，
 * 跳过正在上传/写入中的 run_id）。
 */
export async function saveRunLogRecord(record, options = {}) {
  if (!record || typeof record !== 'object') {
    throw new RunLogOperationError('invalid_record', '无效的运行日志记录')
  }
  const runId = String(record.run_id === undefined || record.run_id === null ? '' : record.run_id)
  if (!validRunId(runId)) {
    throw new RunLogOperationError('invalid_run_id', '无效的 run_id')
  }
  const release = lockRunId(runId)
  if (!release) {
    throw new RunLogOperationError('busy', '该运行日志正在保存或上传中，请稍后重试')
  }
  try {
    const sanitized = sanitizeRecordValue(record, options.literals || [])
    let upload = null
    try {
      const existing = await readEnvelope(runId)
      if (existing && existing.envelope.upload) upload = existing.envelope.upload
    } catch {
      upload = null
    }
    const envelope = { record: sanitized, upload }
    await writeEnvelope(envelope)
    try {
      await cleanupOldRunLogs(options.keep !== undefined ? options.keep : MAX_RUN_LOGS)
    } catch {
      // 清理失败不影响保存结果
    }
    return envelope
  } finally {
    release()
  }
}

/** 读取单条运行日志信封（record + upload），不存在返回 null */
export async function loadRunLogEnvelope(runId) {
  if (!validRunId(runId)) {
    throw new RunLogOperationError('invalid_run_id', '无效的 run_id')
  }
  const found = await readEnvelope(runId)
  return found ? found.envelope : null
}

/** 清理旧日志，保留最近 keep 条；正在上传/写入中的记录不会被删除 */
export async function cleanupOldRunLogs(keep = MAX_RUN_LOGS) {
  const entries = await listEntries()
  entries.sort(compareEntriesNewestFirst)
  let removed = 0
  for (let index = 0; index < entries.length; index += 1) {
    if (index < keep) continue
    const entry = entries[index]
    if (isRunIdLocked(entry.runId)) continue
    if (await deleteEnvelope(entry)) removed += 1
  }
  return removed
}

/** 最近运行日志摘要（按结束时间倒序，重启后从本地存储恢复） */
export async function listRecentRunLogs(limit = MAX_RUN_LOGS) {
  const entries = await listEntries()
  entries.sort(compareEntriesNewestFirst)
  const safeLimit = Number.isFinite(Number(limit)) ? Math.max(0, Math.trunc(Number(limit))) : MAX_RUN_LOGS
  return entries.slice(0, safeLimit).map((entry) => runLogSummaryFromEnvelope(entry.envelope))
}

export async function latestRunLogSummary() {
  const list = await listRecentRunLogs(1)
  return list.length > 0 ? list[0] : null
}

// ==================== 上传 ====================

/**
 * 上传已保存到本地的运行日志：
 * - 同一 run_id 加锁，重复点击/并发上传返回 busy；
 * - 本地已上传直接返回已有 upload_id（不再发请求）；
 * - 上传前再次脱敏并只注入匿名设备 client_id；
 * - 上传失败不改动本地记录，保留本地可重试；成功后写入 upload.upload_id/uploaded_at。
 */
export async function uploadSavedRunLog(runId, options = {}) {
  if (!validRunId(runId)) {
    throw new RunLogOperationError('invalid_run_id', '无效的 run_id')
  }
  const release = lockRunId(runId)
  if (!release) {
    throw new RunLogOperationError('busy', '该运行日志正在上传或处理中，请稍后重试')
  }
  try {
    const found = await readEnvelope(runId)
    if (!found) {
      throw new RunLogOperationError('not_found', '运行日志不存在或尚未保存')
    }
    const envelope = found.envelope
    if (envelope.upload && envelope.upload.upload_id) {
      return {
        run_id: runId,
        upload_id: envelope.upload.upload_id,
        uploaded_at: envelope.upload.uploaded_at || null,
        already_uploaded: true
      }
    }

    let payload
    try {
      payload = JSON.parse(JSON.stringify(envelope.record))
    } catch (error) {
      throw new RunLogOperationError('local', `序列化运行日志失败: ${error && error.message ? error.message : error}`)
    }
    delete payload.upload
    const clientIdSource = options.clientId !== undefined ? options.clientId : getClientId()
    const anonymousClientId = sanitizeClientId(clientIdSource)
    payload.client_id = anonymousClientId || null
    const sanitizedPayload = sanitizeRecordValue(payload, [])

    const response = await uploadRunLog(sanitizedPayload, options)
    const responseRunId = String(response && response.run_id ? response.run_id : '').trim()
    if (responseRunId && responseRunId !== runId) {
      throw new RunLogOperationError('local', '服务端返回的 run_id 与本地记录不一致')
    }
    const uploadId = limitChars(String(response && response.upload_id ? response.upload_id : '').trim(), 128)
    if (!uploadId) {
      throw new RunLogOperationError('local', '服务器响应缺少 upload_id')
    }
    const uploadedAtRaw = String(response && response.uploaded_at ? response.uploaded_at : '').trim()
    const uploadedAt = limitChars(uploadedAtRaw || nowIso(), 64)
    const updated = {
      record: envelope.record,
      upload: { upload_id: uploadId, uploaded_at: uploadedAt }
    }
    try {
      await writeEnvelope(updated)
    } catch (error) {
      throw new RunLogOperationError(
        'local',
        `上传成功但写入本地标记失败: ${error && error.message ? error.message : error}`
      )
    }
    return {
      run_id: runId,
      upload_id: uploadId,
      uploaded_at: uploadedAt,
      already_uploaded: false
    }
  } finally {
    release()
  }
}
