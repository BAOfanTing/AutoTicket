import { APP_VER_NO, CHANNEL, ENDPOINTS } from './constants.js'
import { getResponseDateHeader, requestJson } from './http.js'
import {
  ClockSource,
  DEFAULT_HTTP_TIMEOUT_MS,
  DEFAULT_INFLIGHT_GRACE_MS,
  DEFAULT_MAX_IN_FLIGHT,
  TerminalReason,
  bootstrapClock,
  buildLaunchPlan,
  calibrateMain,
  classifyBusinessResponse,
  classifyHttpStatus,
  effectiveIntervalMs,
  monotonicNow,
  normalizeSafeConfig,
  normalizeTimeSyncPolicy,
  reviewClock,
  serverMsAt,
  targetMonoForServerMs,
  WaveMode
} from './grabCore.js'
import {
  createRunLogSession,
  saveRunLogRecord,
  targetServerTimeFromMs
} from './runLog.js'

// 将真实校时结果转换为运行日志 clock 遥测：缺失/非有限值用 null，
// local_fallback 时 offset/min_rtt 不记录为假 0（与 desktop-rs/engine.rs 对齐）。
function clockInfoFromCalibration(calibration, probeSuccessCount) {
  const fallback = calibration.source === ClockSource.LocalFallback
  const confidence = Number(calibration.confidenceMs)
  return {
    source: calibration.source || null,
    offsetMs: fallback ? null : (Number.isFinite(Number(calibration.offsetMs)) ? Number(calibration.offsetMs) : null),
    minRttMs: fallback ? null : (Number.isFinite(Number(calibration.minRttMs)) ? Number(calibration.minRttMs) : null),
    confidenceMs: Number.isFinite(confidence) ? confidence : null,
    probeSuccessCount: Number.isInteger(probeSuccessCount) ? probeSuccessCount : null
  }
}

const DEFAULT_TIMELINE = Object.freeze({
  mainSyncStartBeforeMs: 60000,
  reviewSyncStartBeforeMs: 15000,
  prewarmStartBeforeMs: 5000,
  prepareBeforeMs: 2000
})

const SOURCE_LABEL = Object.freeze({
  [ClockSource.JsonMilliseconds]: 'JsonMilliseconds',
  [ClockSource.EdgeProbe]: 'EdgeProbe',
  [ClockSource.MinRttDate]: 'MinRttDate',
  [ClockSource.LocalFallback]: 'LocalFallback'
})

function pad(value, width = 2) {
  return String(value).padStart(width, '0')
}

function formatHms(unixMs) {
  const date = new Date(unixMs)
  return `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`
}

function formatHmsMs(unixMs) {
  const date = new Date(unixMs)
  return `${formatHms(unixMs)}.${pad(date.getMilliseconds(), 3)}`
}

function formatNumber(value, digits = 1) {
  return Number.isFinite(value) ? value.toFixed(digits) : '∞'
}

function parseMaybeJson(value) {
  if (value && typeof value === 'object') return value
  if (typeof value === 'string') {
    try {
      return JSON.parse(value)
    } catch {
      return null
    }
  }
  return null
}

function outcomeLabel(outcome) {
  if (!outcome) return 'unknown'
  if (outcome.kind === 'terminal') return `terminal:${outcome.reason}`
  return outcome.kind
}

/**
 * 创建一次账号级抢券运行。
 *
 * @returns {{promise: Promise<Object>, cancel: Function}}
 */
export function runGrabEngine(options = {}) {
  const credentials = options.credentials || {}
  const accountId = String(options.accountId || credentials.loginName || '')
  const crypto = options.crypto
  if (!crypto || typeof crypto.prepare !== 'function' ||
      typeof crypto.finalize !== 'function' || typeof crypto.decrypt !== 'function') {
    throw new Error('缺少抢券加解密适配器')
  }
  const transport = options.transport || {
    request(path, payload, requestOptions = {}) {
      return requestJson(path, payload, requestOptions)
    }
  }
  const onLog = typeof options.onLog === 'function' ? options.onLog : () => {}
  const onSuccess = typeof options.onSuccess === 'function' ? options.onSuccess : () => {}
  const onShot = typeof options.onShot === 'function' ? options.onShot : () => {}
  const targetServerMs = Number(options.targetServerMs)
  if (!Number.isFinite(targetServerMs)) {
    throw new Error('目标服务器时间无效')
  }

  const timeline = { ...DEFAULT_TIMELINE, ...(options.timeline || {}) }
  const timeSyncPolicy = normalizeTimeSyncPolicy(options.timeSync || {})
  const intervalMs = Number.isFinite(Number(options.intervalMs))
    ? Number(options.intervalMs)
    : Math.max(0, Number(options.timeSleep) || 0.1) * 1000
  const safe = normalizeSafeConfig({
    waveMode: options.waveMode === WaveMode.Standard ? WaveMode.Standard : WaveMode.Optimized,
    runCount: options.runCount,
    intervalMs,
    minIntervalMs: options.minIntervalMs,
    maxInFlight: options.maxInFlight || DEFAULT_MAX_IN_FLIGHT,
    advanceMs: options.advanceMs || 0,
    targetSuccesses: options.targetSuccesses || 1,
    httpTimeoutMs: options.httpTimeoutMs || DEFAULT_HTTP_TIMEOUT_MS,
    inflightGraceMs: options.inflightGraceMs === undefined
      ? DEFAULT_INFLIGHT_GRACE_MS
      : options.inflightGraceMs
  })
  const spinWindowMs = Math.max(5, Number(options.spinWindowMs) || 80)

  // 每次抢券任务一个独立 RunLogSession（UUID run_id），只记录本任务真实诊断。
  const runLogOptions = (options.runLog && typeof options.runLog === 'object') ? options.runLog : {}
  const runLogSession = options.runLog === false
    ? null
    : createRunLogSession({
      runId: runLogOptions.runId,
      appVersion: runLogOptions.appVersion,
      platform: runLogOptions.platform,
      config: {
        exchange_id: credentials.exchangeId === undefined || credentials.exchangeId === null
          ? ''
          : String(credentials.exchangeId),
        run_count: safe.runCount,
        interval_ms: safe.intervalMs,
        wave_mode: safe.waveMode
      },
      targetServerTime: runLogOptions.targetServerTime || targetServerTimeFromMs(targetServerMs),
      clientId: runLogOptions.clientId || null,
      sensitiveLiterals: [
        credentials.loginName,
        credentials.userId,
        credentials.sesId,
        ...(Array.isArray(runLogOptions.sensitiveLiterals) ? runLogOptions.sensitiveLiterals : [])
      ]
    })

  let cancelled = false
  let userCancelled = false
  let breakerReason = null
  let successCount = 0
  let sentShots = 0
  let cancelledShots = 0
  let graceTimer = null
  let activeShots = []
  let clockInfo = null
  let probeSuccessCount = null
  let prewarmSuccess = null
  let prewarmError = null
  let finalized = false
  let finalizedSummary = null
  const inFlight = new Map()
  const activeRequests = new Set()
  const cancelWaiters = new Set()

  const log = (message, level = 'info') => onLog(String(message), level)

  const recordEvent = (level, type, message) => {
    if (!runLogSession) return
    try {
      runLogSession.recordEvent(level, type, message)
    } catch {
      // 运行日志采集异常不影响抢券引擎
    }
  }

  // 同时输出引擎阶段事件到运行日志与原有 UI 日志
  const stageLog = (stage, message, level = 'info') => {
    recordEvent(level, stage, message)
    log(message, level)
  }

  const finalizeRunLog = (summary) => {
    if (finalized) return finalizedSummary
    finalized = true
    const result = {
      plannedShots: summary.plannedShots,
      sentShots: summary.sentShots,
      cancelledShots: summary.cancelledShots,
      successCount: summary.successCount,
      breakerReason: summary.breakerReason === undefined ? null : summary.breakerReason,
      cancelledByCaller: Boolean(summary.cancelledByCaller),
      clock: summary.clock !== undefined ? summary.clock : clockInfo,
      prewarmSuccess: summary.prewarmSuccess !== undefined ? summary.prewarmSuccess : prewarmSuccess,
      prewarmError: summary.prewarmError !== undefined ? summary.prewarmError : prewarmError,
      runLogRecord: null,
      runLogSaved: null
    }
    if (summary.engineError !== undefined) result.engineError = summary.engineError
    if (runLogSession) {
      try {
        const record = runLogSession.finish(result)
        result.runLogRecord = record
        if (runLogOptions.persist === false) {
          result.runLogSaved = Promise.resolve(null)
        } else {
          result.runLogSaved = Promise.resolve()
            .then(() => saveRunLogRecord(record))
            .catch((error) => {
              result.runLogSaveError = error
              return null
            })
        }
      } catch (error) {
        result.runLogError = error
        result.runLogSaved = Promise.resolve(null)
      }
    }
    finalizedSummary = result
    return result
  }

  const notifyCancelWaiters = () => {
    const waiters = Array.from(cancelWaiters)
    cancelWaiters.clear()
    waiters.forEach((resolve) => {
      try {
        resolve(false)
      } catch {
        // 忽略单个等待者异常
      }
    })
  }

  const waitInterruptible = (ms) => new Promise((resolve) => {
    if (cancelled) {
      resolve(false)
      return
    }
    let done = false
    const finish = (result) => {
      if (done) return
      done = true
      clearTimeout(timer)
      cancelWaiters.delete(onCancel)
      resolve(result)
    }
    const onCancel = () => finish(false)
    const timer = setTimeout(() => finish(true), Math.max(0, ms))
    cancelWaiters.add(onCancel)
  })

  const waitUntilCoarse = async (deadlineMono) => {
    while (!cancelled) {
      const remaining = deadlineMono - monotonicNow()
      if (remaining <= 0) return true
      if (!(await waitInterruptible(remaining))) return false
    }
    return false
  }

  const waitUntilPrecise = async (deadlineMono) => {
    while (!cancelled) {
      const remaining = deadlineMono - monotonicNow()
      if (remaining <= 0) return !cancelled
      if (remaining > spinWindowMs) {
        if (!(await waitInterruptible(remaining - spinWindowMs))) return false
      } else {
        while (monotonicNow() < deadlineMono) {
          if (cancelled) return false
        }
        return !cancelled
      }
    }
    return false
  }

  const abortActiveRequests = () => {
    activeRequests.forEach((handle) => {
      try {
        if (handle && typeof handle.abort === 'function') handle.abort()
      } catch {
        // 忽略
      }
    })
    activeRequests.clear()
  }

  const abortAllInFlight = (message) => {
    const entries = Array.from(inFlight.values())
    inFlight.clear()
    if (entries.length === 0) return
    entries.forEach((entry) => {
      try {
        entry.abort()
      } catch {
        // 忽略
      }
      try {
        entry.forceReject(new Error('aborted_after_grace'))
      } catch {
        // 忽略
      }
    })
    stageLog('engine', `${message}：cancelled_in_flight=${entries.length}，已 abort 剩余在途请求`, 'warn')
  }

  const scheduleGraceAbort = () => {
    if (graceTimer) return
    graceTimer = setTimeout(() => {
      graceTimer = null
      abortAllInFlight(`熔断宽限期 ${safe.inflightGraceMs}ms 结束`)
    }, safe.inflightGraceMs)
  }

  const tripBreaker = (reason, message) => {
    if (breakerReason || userCancelled) return false
    breakerReason = reason
    cancelled = true
    notifyCancelWaiters()
    if (runLogSession) {
      try {
        runLogSession.recordCircuitOpen(reason, message)
      } catch {
        // 忽略
      }
    }
    log(`熔断触发 reason=${reason}：${message}；已取消该账号所有未发射排程`, 'warn')
    scheduleGraceAbort()
    return true
  }

  const cancel = () => {
    if (userCancelled) return
    userCancelled = true
    cancelled = true
    recordEvent('warn', 'engine', '用户主动停止任务')
    if (graceTimer) {
      clearTimeout(graceTimer)
      graceTimer = null
    }
    notifyCancelWaiters()
    abortActiveRequests()
    abortAllInFlight('用户停止')
  }

  const request = (path, payload, timeout) => {
    const handle = transport.request(path, payload, { timeout })
    if (!handle || !handle.promise) {
      throw new Error('传输层未返回可等待的请求句柄')
    }
    return handle
  }

  const queryPrepared = crypto.prepare({
    channel: CHANNEL,
    app_ver_no: APP_VER_NO,
    timestamp: 0,
    login_name: credentials.loginName,
    ses_id: credentials.sesId
  })
  const buildQueryPayload = () => crypto.finalize(queryPrepared, { timestamp: String(Date.now()) })

  const probeOnce = async () => {
    const startedMono = monotonicNow()
    const handle = request(ENDPOINTS.query, buildQueryPayload(), 2000)
    activeRequests.add(handle)
    try {
      const meta = await handle.promise
      const finishedMono = monotonicNow()
      return {
        statusCode: Number(meta && meta.statusCode) || 0,
        dateHeader: getResponseDateHeader(meta && meta.header),
        jsonBody: parseMaybeJson(meta && meta.data),
        startedMono,
        headersMono: finishedMono,
        finishedMono
      }
    } finally {
      activeRequests.delete(handle)
    }
  }

  const buildExchangePrepared = () => crypto.prepare({
    channel: CHANNEL,
    app_ver_no: APP_VER_NO,
    timestamp: 0,
    login_name: credentials.loginName,
    user_id: credentials.userId || credentials.loginName,
    ses_id: credentials.sesId,
    exchange_id: String(credentials.exchangeId)
  })

  const finishPrepared = (prepared, timestampMs) => {
    return crypto.finalize(prepared, { timestamp: String(timestampMs) })
  }

  const warmConnection = async () => {
    const handle = request(ENDPOINTS.query, buildQueryPayload(), 3000)
    activeRequests.add(handle)
    try {
      const meta = await handle.promise
      if (!meta || meta.statusCode < 200 || meta.statusCode >= 300) {
        return { status: 'unavailable', reason: `HTTP ${meta ? meta.statusCode : '无响应'}` }
      }
      const outer = parseMaybeJson(meta.data)
      if (!outer || !outer.data2) {
        return { status: 'unavailable', reason: '鉴权查询响应没有 data2' }
      }
      let parsed
      try {
        parsed = JSON.parse(crypto.decrypt(outer.data2))
      } catch (error) {
        return { status: 'unavailable', reason: `鉴权响应解析失败: ${error.message || error}` }
      }
      return String(parsed && parsed.result) === '0'
        ? { status: 'valid' }
        : { status: 'session_expired', reason: (parsed && parsed.msg) || '会话已失效' }
    } catch (error) {
      return { status: 'unavailable', reason: error.message || String(error) }
    } finally {
      activeRequests.delete(handle)
    }
  }

  const emitShot = (diagnostic) => {
    if (runLogSession) {
      try {
        runLogSession.recordShot(diagnostic)
      } catch {
        // 忽略
      }
    }
    try {
      onShot(diagnostic)
    } catch {
      // 回调异常不影响引擎
    }
    if (runLogSession) {
      try {
        const rttText = diagnostic.rttMs === null || diagnostic.rttMs === undefined
          ? '--'
          : formatNumber(diagnostic.rttMs)
        runLogSession.recordEvent(
          diagnostic.outcome && diagnostic.outcome.kind === 'success' ? 'info' : 'warn',
          'shot',
          `第 ${diagnostic.shotIndex} 枪完成 request_id=${diagnostic.requestId} ` +
          `结果=${outcomeLabel(diagnostic.outcome)} RTT=${rttText}ms ` +
          `业务=${diagnostic.businessCode || '--'}/${diagnostic.businessMsg || '--'}`
        )
      } catch {
        // 忽略
      }
    }
    const estimated = diagnostic.estimatedServerArrivalUnixMs === null ||
      diagnostic.estimatedServerArrivalUnixMs === undefined
      ? '--'
      : formatHmsMs(diagnostic.estimatedServerArrivalUnixMs)
    const rtt = diagnostic.rttMs === null || diagnostic.rttMs === undefined
      ? '--'
      : formatNumber(diagnostic.rttMs)
    log(
      `第 ${diagnostic.shotIndex} 枪 request_id=${diagnostic.requestId} ` +
      `计划=${formatHmsMs(diagnostic.plannedLaunchUnixMs)} ` +
      `实际=${formatHmsMs(diagnostic.actualLaunchUnixMs)} 预计到达=${estimated} ` +
      `RTT=${rtt}ms Date=${diagnostic.responseDate || '--'} ` +
      `业务=${diagnostic.businessCode || '--'}/${diagnostic.businessMsg || '--'} ` +
      `结果=${outcomeLabel(diagnostic.outcome)} 熔断=${diagnostic.circuitBreakerTripped ? '是' : '否'}` +
      (diagnostic.error ? ` 错误=${diagnostic.error}` : ''),
      diagnostic.outcome && diagnostic.outcome.kind === 'success' ? 'info' : 'warn'
    )
  }

  const makeDiagnostic = (launch, clock, actualServerMs, extra = {}) => ({
    accountId,
    requestId: launch.requestId,
    shotIndex: launch.shotIndex,
    plannedLaunchUnixMs: launch.plannedServerMs,
    actualLaunchUnixMs: actualServerMs,
    estimatedServerArrivalUnixMs: Math.round(actualServerMs + clock.minRttMs / 2),
    rttMs: null,
    responseDate: '',
    businessCode: null,
    businessMsg: null,
    outcome: { kind: 'retryable' },
    circuitBreakerTripped: false,
    error: null,
    ...extra
  })

  const emitSkipped = (launch, clock, reason) => {
    cancelledShots += 1
    emitShot(makeDiagnostic(launch, clock, serverMsAt(clock, monotonicNow()), {
      estimatedServerArrivalUnixMs: null,
      outcome: { kind: 'cancelled_before_send' },
      error: reason
    }))
  }

  const semaphore = { limit: safe.maxInFlight, active: 0, waiters: [] }
  const acquireSlot = () => {
    if (cancelled) return Promise.resolve(false)
    if (semaphore.active < semaphore.limit) {
      semaphore.active += 1
      return Promise.resolve(true)
    }
    return new Promise((resolve) => {
      let done = false
      const waiter = () => {
        if (done) return
        done = true
        cancelWaiters.delete(onCancel)
        resolve(true)
      }
      const onCancel = () => {
        if (done) return
        done = true
        const index = semaphore.waiters.indexOf(waiter)
        if (index >= 0) semaphore.waiters.splice(index, 1)
        resolve(false)
      }
      semaphore.waiters.push(waiter)
      cancelWaiters.add(onCancel)
    })
  }
  const releaseSlot = () => {
    const waiter = semaphore.waiters.shift()
    if (waiter) waiter()
    else semaphore.active = Math.max(0, semaphore.active - 1)
  }

  const processExchangeResponse = async ({ meta, launch, clock, actualLaunchServerMs, sendMono }) => {
    const rttMs = Math.max(0, monotonicNow() - sendMono)
    const responseDate = getResponseDateHeader(meta && meta.header)
    const diagnostic = makeDiagnostic(launch, clock, actualLaunchServerMs, {
      rttMs,
      responseDate
    })
    const statusCode = Number(meta && meta.statusCode) || 0
    const httpOutcome = classifyHttpStatus(statusCode)
    if (httpOutcome.kind !== 'http_ok') {
      diagnostic.businessCode = httpOutcome.code
      diagnostic.businessMsg = httpOutcome.msg
      diagnostic.outcome = httpOutcome.kind === 'terminal'
        ? { kind: 'terminal', reason: httpOutcome.reason }
        : { kind: 'retryable' }
      diagnostic.error = httpOutcome.msg
      if (httpOutcome.kind === 'terminal') {
        diagnostic.circuitBreakerTripped = tripBreaker(
          httpOutcome.reason,
          `HTTP ${statusCode} 触发账号级熔断`
        )
      }
      emitShot(diagnostic)
      return
    }

    const outer = parseMaybeJson(meta && meta.data)
    if (!outer || !outer.data2) {
      diagnostic.outcome = { kind: 'response_parse_error' }
      diagnostic.error = '响应中没有 data2 字段'
      emitShot(diagnostic)
      return
    }

    let parsed
    try {
      parsed = JSON.parse(crypto.decrypt(outer.data2))
    } catch (error) {
      diagnostic.outcome = { kind: 'response_parse_error' }
      diagnostic.error = `解密失败: ${error.message || error}`
      emitShot(diagnostic)
      return
    }

    const business = classifyBusinessResponse(parsed)
    diagnostic.businessCode = business.code || null
    diagnostic.businessMsg = business.msg || null

    if (business.kind === 'success') {
      successCount += 1
      diagnostic.outcome = { kind: 'success' }
      recordEvent(
        'info',
        'success',
        `抢到票了！request_id=${launch.requestId} shot_index=${launch.shotIndex}`
      )
      if (successCount >= safe.targetSuccesses) {
        diagnostic.circuitBreakerTripped = tripBreaker(
          TerminalReason.SuccessTargetReached,
          '达到目标成功数，取消其余未发射排班'
        )
      }
      emitShot(diagnostic)
      onSuccess({
        accountId,
        requestId: launch.requestId,
        shotIndex: launch.shotIndex,
        exchangeId: String(credentials.exchangeId),
        businessCode: business.code,
        businessMsg: business.msg,
        rawResponse: JSON.stringify(parsed),
        rttMs,
        waveMode: safe.waveMode,
        runCount: safe.runCount,
        intervalMs: effectiveIntervalMs(safe.waveMode, safe.intervalMs),
        advanceMs: safe.advanceMs
      })
      return
    }

    if (business.kind === 'terminal') {
      diagnostic.outcome = { kind: 'terminal', reason: business.reason }
      diagnostic.circuitBreakerTripped = tripBreaker(
        business.reason,
        `业务终态触发熔断: ${business.msg}`
      )
      emitShot(diagnostic)
      return
    }

    diagnostic.outcome = { kind: 'retryable' }
    emitShot(diagnostic)
  }

  const runShot = async (launch, prepared, clock, targetMono) => {
    const scheduledMono = targetMono + launch.offsetMs
    let slotHeld = false
    try {
      if (!(await waitUntilPrecise(scheduledMono - 2))) {
        emitSkipped(launch, clock, '排班已取消，未发送')
        return
      }

      let timestampMs = launch.plannedServerMs
      let payload = finishPrepared(prepared, timestampMs)

      if (!(await waitUntilPrecise(scheduledMono))) {
        emitSkipped(launch, clock, '排班已取消，未发送')
        return
      }

      if (!(await acquireSlot())) {
        emitSkipped(launch, clock, '等待并发许可时熔断/取消')
        return
      }
      slotHeld = true
      if (cancelled) {
        emitSkipped(launch, clock, '排班已取消，未发送')
        return
      }

      const nowServerMs = serverMsAt(clock, monotonicNow())
      if (nowServerMs > timestampMs + 1) {
        timestampMs = nowServerMs
        payload = finishPrepared(prepared, timestampMs)
      }

      const sendMono = monotonicNow()
      const actualLaunchServerMs = serverMsAt(clock, sendMono)
      sentShots += 1
      stageLog('shot', `第 ${launch.shotIndex} 枪发射 request_id=${launch.requestId}`, 'info')

      let handle
      try {
        handle = request(ENDPOINTS.exchange, payload, safe.httpTimeoutMs)
      } catch (error) {
        emitShot(makeDiagnostic(launch, clock, actualLaunchServerMs, {
          estimatedServerArrivalUnixMs: null,
          outcome: { kind: 'network_error' },
          error: error.message || String(error)
        }))
        return
      }

      let forceReject
      const forcePromise = new Promise((_, reject) => {
        forceReject = reject
      })
      const entry = {
        abort: () => {
          if (handle && typeof handle.abort === 'function') handle.abort()
        },
        forceReject
      }
      inFlight.set(launch.shotIndex, entry)
      const timeoutTimer = setTimeout(() => {
        try {
          entry.abort()
        } catch {
          // 忽略
        }
        try {
          forceReject(new Error(`请求超时（${safe.httpTimeoutMs}ms）`))
        } catch {
          // 忽略
        }
      }, safe.httpTimeoutMs)

      let meta
      try {
        meta = await Promise.race([handle.promise, forcePromise])
      } catch (error) {
        inFlight.delete(launch.shotIndex)
        clearTimeout(timeoutTimer)
        emitShot(makeDiagnostic(launch, clock, actualLaunchServerMs, {
          rttMs: Math.max(0, monotonicNow() - sendMono),
          outcome: { kind: 'network_error' },
          error: error.message || String(error)
        }))
        return
      }
      inFlight.delete(launch.shotIndex)
      clearTimeout(timeoutTimer)
      await processExchangeResponse({ meta, launch, clock, actualLaunchServerMs, sendMono })
    } finally {
      if (slotHeld) releaseSlot()
    }
  }

  const runBody = async () => {
    const emptySummary = () => ({
      plannedShots: 0,
      sentShots,
      cancelledShots,
      successCount,
      breakerReason,
      cancelledByCaller: userCancelled,
      clock: clockInfo,
      prewarmSuccess,
      prewarmError
    })

    const approximateTargetMono = monotonicNow() + (targetServerMs - Date.now())
    let mainStartMono = approximateTargetMono - timeline.mainSyncStartBeforeMs
    if (mainStartMono > monotonicNow() + 5000) {
      const coarse = await bootstrapClock(probeOnce)
      if (coarse) {
        mainStartMono = targetMonoForServerMs(coarse, targetServerMs) - timeline.mainSyncStartBeforeMs
        stageLog(
          'clock_sync',
          `启动粗校准完成 offset=${coarse.offsetMs >= 0 ? '+' : ''}${formatNumber(coarse.offsetMs)}ms ` +
          `source=${SOURCE_LABEL[coarse.source] || coarse.source}，已校正主校准等待时刻`,
          'info'
        )
      }
    }
    if (cancelled) return finalizeRunLog(emptySummary())

    const mainStartUnix = Date.now() + (mainStartMono - monotonicNow())
    stageLog('timeline', `等待进入主校准窗口（预计于 ${formatHms(mainStartUnix)} 开始）`, 'info')
    if (!(await waitUntilCoarse(mainStartMono))) return finalizeRunLog(emptySummary())

    stageLog('clock_sync', '开始主校准采样：优先毫秒时间戳，其次跨秒边沿探测/min-RTT 滤波', 'info')
    const main = await calibrateMain(probeOnce, timeSyncPolicy, { isCancelled: () => cancelled })
    probeSuccessCount = Number.isFinite(Number(main.diagnostics.successfulSamples))
      ? Math.max(0, Math.trunc(Number(main.diagnostics.successfulSamples)))
      : null
    clockInfo = clockInfoFromCalibration(main.calibration, probeSuccessCount)
    if (cancelled) return finalizeRunLog(emptySummary())
    stageLog(
      'clock_sync',
      `主校准完成 source=${SOURCE_LABEL[main.calibration.source] || main.calibration.source} ` +
      `offset=${main.calibration.offsetMs >= 0 ? '+' : ''}${formatNumber(main.calibration.offsetMs)}ms ` +
      `min_rtt=${formatNumber(main.calibration.minRttMs)}ms ` +
      `confidence=${formatNumber(main.calibration.confidenceMs)}ms ` +
      `samples=${main.diagnostics.successfulSamples} ` +
      `edge_attempts=${main.diagnostics.edgeProbeAttempts} ` +
      `edge_samples=${main.diagnostics.edgeProbeSamples}`,
      main.calibration.source === ClockSource.LocalFallback ? 'warn' : 'info'
    )
    if (timeSyncPolicy.enableEdgeProbing) {
      if (main.diagnostics.edgeBoundaryServerMs !== null) {
        stageLog(
          'clock_sync',
          `边沿探测完成：采样 ${main.diagnostics.edgeProbeAttempts} 次，` +
          `有效样本 ${main.diagnostics.edgeProbeSamples} 个，捕捉到 HTTP Date 秒跳变边沿 ` +
          `server_ms=${main.diagnostics.edgeBoundaryServerMs}，` +
          `采样间隔 ${formatNumber(main.diagnostics.edgeGapMs)}ms，` +
          `时间分辨率不确定度 ±${formatNumber((main.diagnostics.edgeGapMs || 0) / 2)}ms`,
          'info'
        )
      }
      if (main.diagnostics.edgeDegradationReason) {
        stageLog(
          'clock_sync',
          `边沿探测降级：${main.diagnostics.edgeDegradationReason}` +
          `（探测采样 ${main.diagnostics.edgeProbeAttempts} 次，有效样本 ${main.diagnostics.edgeProbeSamples} 个）`,
          'warn'
        )
      }
    } else {
      stageLog('clock_sync', '跨秒边缘探测已关闭（enable_edge_probing=false），使用低频 min-RTT 滤波', 'info')
    }
    if (main.calibration.source === ClockSource.LocalFallback) {
      stageLog('clock_sync', '所有服务器对时请求均失败，已显著降级为本地系统时钟', 'error')
    }

    let clock = main.calibration
    let targetMono = targetMonoForServerMs(clock, targetServerMs)
    const reviewAtMono = targetMono - timeline.reviewSyncStartBeforeMs
    if (!(await waitUntilCoarse(reviewAtMono))) return finalizeRunLog(emptySummary())

    const review = await reviewClock(clock, probeOnce, timeSyncPolicy, { isCancelled: () => cancelled })
    if (cancelled) return finalizeRunLog(emptySummary())
    stageLog('clock_sync', `临近复核：${review.reason}`, review.updated ? 'info' : 'warn')
    if (review.observedRttMs !== null && review.observedRttMs !== undefined) {
      probeSuccessCount = (probeSuccessCount || 0) + 1
    }
    clock = review.calibration
    clockInfo = clockInfoFromCalibration(clock, probeSuccessCount)
    targetMono = targetMonoForServerMs(clock, targetServerMs)

    const prewarmAtMono = targetMono - timeline.prewarmStartBeforeMs
    if (!(await waitUntilCoarse(prewarmAtMono))) return finalizeRunLog(emptySummary())
    const prewarm = await warmConnection()
    if (cancelled) return finalizeRunLog(emptySummary())
    if (prewarm.status === 'valid') {
      prewarmSuccess = true
      prewarmError = null
      stageLog('prewarm', '长连接预热完成，ses_id 校验有效', 'info')
    } else if (prewarm.status === 'session_expired') {
      prewarmSuccess = false
      prewarmError = '预热校验发现 ses_id 已失效'
      tripBreaker(TerminalReason.SessionExpired, '预热校验发现 ses_id 已失效')
      return finalizeRunLog(emptySummary())
    } else {
      prewarmSuccess = false
      prewarmError = prewarm.reason || '连接预热不可用'
      stageLog('prewarm', `连接预热/会话复核暂不可用，继续等待目标时刻: ${prewarm.reason}`, 'warn')
    }

    const prepareAtMono = targetMono - timeline.prepareBeforeMs
    if (!(await waitUntilCoarse(prepareAtMono))) return finalizeRunLog(emptySummary())
    let preparedShots
    try {
      preparedShots = Array.from({ length: safe.runCount }, (_, index) => buildExchangePrepared(index))
    } catch (error) {
      stageLog('prepare', `请求预处理失败: ${error.message || error}`, 'error')
      return finalizeRunLog(emptySummary())
    }
    stageLog(
      'prepare',
      `已提前完成 ${preparedShots.length} 个请求的 RSA 加密与 3DES 字段预处理，` +
      '发射前仅填充 timestamp 并签名',
      'info'
    )

    if (cancelled) return finalizeRunLog(emptySummary())
    const targetUnixNow = Date.now() + (targetMono - monotonicNow())
    const targetServerNow = serverMsAt(clock, monotonicNow())
    const targetForPlan = targetServerMs
    const launches = buildLaunchPlan(safe, clock.minRttMs, targetForPlan)
    stageLog(
      'timeline',
      `开始按波次排班：目标=${formatHmsMs(targetUnixNow)} 模式=${safe.waveMode === WaveMode.Standard ? '标准' : '优化'} ` +
      `次数=${launches.length} 间隔=${effectiveIntervalMs(safe.waveMode, safe.intervalMs)}ms ` +
      `硬下限=${safe.minIntervalMs}ms 并发上限=${safe.maxInFlight} ` +
      `当前服务器时间=${formatHmsMs(targetServerNow)}`,
      'info'
    )

    activeShots = launches.map((launch, index) =>
      runShot(launch, preparedShots[index], clock, targetMono)
    )
    await Promise.allSettled(activeShots)
    if (graceTimer) {
      clearTimeout(graceTimer)
      graceTimer = null
    }

    return finalizeRunLog({
      plannedShots: launches.length,
      sentShots,
      cancelledShots,
      successCount,
      breakerReason,
      cancelledByCaller: userCancelled,
      clock: clockInfo,
      prewarmSuccess,
      prewarmError
    })
  }

  const promise = runBody().catch((error) => {
    recordEvent('error', 'engine', `抢券引擎异常: ${error && error.message ? error.message : error}`)
    let summary = null
    try {
      summary = finalizeRunLog({
        plannedShots: 0,
        sentShots,
        cancelledShots,
        successCount,
        breakerReason,
        cancelledByCaller: userCancelled,
        clock: clockInfo,
        prewarmSuccess,
        prewarmError,
        engineError: error && error.message ? error.message : String(error)
      })
    } catch {
      summary = null
    }
    if (error && typeof error === 'object') {
      try {
        error.runLogRecord = summary ? summary.runLogRecord : null
        error.runLogSaved = summary ? summary.runLogSaved : null
      } catch {
        // 忽略
      }
    }
    throw error
  })

  return { promise, cancel }
}
