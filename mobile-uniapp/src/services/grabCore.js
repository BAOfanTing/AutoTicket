// 抢券核心纯逻辑（与 desktop-rs/src/engine.rs 行为对齐，可在 Node 中独立测试）

export const MAX_RUN_COUNT = 50
export const DEFAULT_MIN_INTERVAL_MS = 50
export const DEFAULT_INTERVAL_MS = 100
export const OPTIMIZED_DENSE_GAP_MS = 100
export const DEFAULT_HTTP_TIMEOUT_MS = 8000
export const DEFAULT_INFLIGHT_GRACE_MS = 1500
export const DEFAULT_MAX_IN_FLIGHT = 12

export const WaveMode = Object.freeze({
  Standard: 'standard',
  Optimized: 'optimized'
})

export const TerminalReason = Object.freeze({
  SoldOut: 'sold_out',
  ClaimLimitReached: 'claim_limit_reached',
  LimitReached: 'limit_reached',
  ActivityEnded: 'activity_ended',
  SessionExpired: 'session_expired',
  RiskControlled: 'risk_controlled',
  SuccessTargetReached: 'success_target_reached'
})

export const ClockSource = Object.freeze({
  JsonMilliseconds: 'json_milliseconds',
  EdgeProbe: 'edge_probe',
  MinRttDate: 'min_rtt_date',
  LocalFallback: 'local_fallback'
})

export const DEFAULT_TIME_SYNC_POLICY = Object.freeze({
  enableEdgeProbing: true,
  mainSampleCount: 4,
  sampleSpacingMs: 100,
  edgeProbeIntervalMs: 60,
  edgeProbeDurationMs: 1200,
  fallbackSpacingMs: 120,
  reviewMaxRttFactor: 1.5,
  reviewOffsetThresholdMs: 25,
  maxConsecutiveProbeFailures: 2
})

const clamp = (value, min, max) => Math.min(max, Math.max(min, value))

export function normalizeSafeConfig(config = {}) {
  const minIntervalMs = Math.max(Number(config.minIntervalMs) || 0, DEFAULT_MIN_INTERVAL_MS)
  const runCount = clamp(Math.trunc(Number(config.runCount) || 10), 1, MAX_RUN_COUNT)
  const intervalMs = Math.max(Number(config.intervalMs) || 0, minIntervalMs)
  return {
    waveMode: config.waveMode === WaveMode.Standard ? WaveMode.Standard : WaveMode.Optimized,
    runCount,
    intervalMs,
    minIntervalMs,
    maxInFlight: clamp(Math.trunc(Number(config.maxInFlight) || DEFAULT_MAX_IN_FLIGHT), 1, MAX_RUN_COUNT),
    advanceMs: Number(config.advanceMs) || 0,
    targetSuccesses: clamp(Math.trunc(Number(config.targetSuccesses) || 1), 1, MAX_RUN_COUNT),
    httpTimeoutMs: Math.max(1, Math.trunc(Number(config.httpTimeoutMs) || DEFAULT_HTTP_TIMEOUT_MS)),
    inflightGraceMs: clamp(
      Number.isFinite(Number(config.inflightGraceMs))
        ? Math.trunc(Number(config.inflightGraceMs))
        : DEFAULT_INFLIGHT_GRACE_MS,
      0,
      30000
    )
  }
}

export function normalizeTimeSyncPolicy(policy = {}) {
  const merged = { ...DEFAULT_TIME_SYNC_POLICY, ...(policy || {}) }
  return {
    enableEdgeProbing: merged.enableEdgeProbing !== false,
    mainSampleCount: clamp(Math.trunc(Number(merged.mainSampleCount) || 4), 3, 5),
    sampleSpacingMs: clamp(Math.trunc(Number(merged.sampleSpacingMs) || 100), 10, 1000),
    edgeProbeIntervalMs: clamp(Math.trunc(Number(merged.edgeProbeIntervalMs) || 60), 10, 500),
    edgeProbeDurationMs: clamp(Math.trunc(Number(merged.edgeProbeDurationMs) || 1200), 100, 5000),
    fallbackSpacingMs: clamp(Math.trunc(Number(merged.fallbackSpacingMs) || 120), 10, 2000),
    reviewMaxRttFactor: Math.max(1, Number(merged.reviewMaxRttFactor) || 1.5),
    reviewOffsetThresholdMs: Math.max(0, Number(merged.reviewOffsetThresholdMs) || 0),
    maxConsecutiveProbeFailures: Math.max(1, Math.trunc(Number(merged.maxConsecutiveProbeFailures) || 2))
  }
}

export function classifyBusinessResponse(parsed) {
  const object = parsed && typeof parsed === 'object' ? parsed : {}
  const code = object.result !== undefined && object.result !== null ? String(object.result) : ''
  const msg = String(object.msg === undefined || object.msg === null ? '' : object.msg)

  if (msg.trim() === '兑换成功') {
    return { kind: 'success', code, msg }
  }
  if (
    msg.includes('已抢完') ||
    msg.includes('抢光') ||
    msg.includes('库存不足') ||
    msg.trim() === '手慢啦，优惠券被抢光了'
  ) {
    return { kind: 'terminal', reason: TerminalReason.SoldOut, code, msg }
  }
  if (
    msg.includes('最多兑换') ||
    msg.includes('每天最多') ||
    msg.includes('不可重复') ||
    msg.includes('重复兑换')
  ) {
    return { kind: 'terminal', reason: TerminalReason.LimitReached, code, msg }
  }
  if (msg.includes('领取上限') || msg.includes('已达上限')) {
    return {
      kind: 'terminal',
      reason: code === '999992' ? TerminalReason.LimitReached : TerminalReason.ClaimLimitReached,
      code,
      msg
    }
  }
  if (msg.includes('活动已结束') || msg.includes('活动结束')) {
    return { kind: 'terminal', reason: TerminalReason.ActivityEnded, code, msg }
  }
  if (
    msg.includes('登录失效') ||
    msg.includes('登录已失效') ||
    msg.includes('登录状态失效') ||
    msg.includes('登录过期') ||
    msg.includes('登录已过期') ||
    msg.includes('未登录') ||
    msg.includes('重新登录') ||
    msg.includes('会话已失效') ||
    msg.includes('会话失效') ||
    msg.includes('会话过期') ||
    msg.includes('ses_id已失效') ||
    msg.includes('ses_id失效')
  ) {
    return { kind: 'terminal', reason: TerminalReason.SessionExpired, code, msg }
  }
  if (
    msg.includes('风控') ||
    msg.includes('操作频繁') ||
    msg.includes('请求频繁') ||
    msg.includes('异常操作') ||
    msg.includes('账号异常')
  ) {
    return { kind: 'terminal', reason: TerminalReason.RiskControlled, code, msg }
  }
  return { kind: 'retryable', code, msg }
}

export function classifyHttpStatus(statusCode) {
  const status = Number(statusCode) || 0
  if (status === 401) {
    return { kind: 'terminal', reason: TerminalReason.SessionExpired, code: '401', msg: 'HTTP 401' }
  }
  if (status === 403 || status === 429) {
    return { kind: 'terminal', reason: TerminalReason.RiskControlled, code: String(status), msg: `HTTP ${status}` }
  }
  if (status >= 200 && status < 300) {
    return { kind: 'http_ok', code: String(status), msg: '' }
  }
  return { kind: 'retryable', code: String(status), msg: `HTTP ${status}` }
}

export function optimizedWaveOffsets(count) {
  const START_OFFSET_MS = -50
  const DENSE_GAP_MS = OPTIMIZED_DENSE_GAP_MS
  const DENSE_SHOTS = 10
  const TRANSITION_GAPS_MS = [250, 350]
  const TAIL_GAP_MS = 500
  const total = Math.max(0, Math.trunc(Number(count) || 0))
  if (total === 0) return []

  const offsets = [START_OFFSET_MS]
  for (let index = 1; index < Math.min(total, DENSE_SHOTS); index += 1) {
    offsets.push(offsets[offsets.length - 1] + DENSE_GAP_MS)
  }
  for (const gap of TRANSITION_GAPS_MS) {
    if (offsets.length >= total) break
    offsets.push(offsets[offsets.length - 1] + gap)
  }
  while (offsets.length < total) {
    offsets.push(offsets[offsets.length - 1] + TAIL_GAP_MS)
  }
  return offsets
}

export function effectiveIntervalMs(waveMode, intervalMs) {
  if (waveMode === WaveMode.Standard) {
    return Math.max(Number(intervalMs) || 0, DEFAULT_MIN_INTERVAL_MS)
  }
  return OPTIMIZED_DENSE_GAP_MS
}

export function enforceMinInterval(offsets, minIntervalMs) {
  for (let index = 1; index < offsets.length; index += 1) {
    const minimum = offsets[index - 1] + minIntervalMs
    if (offsets[index] < minimum) offsets[index] = minimum
  }
  return offsets
}

export function newRequestId(nowMs = Date.now()) {
  const random = Math.random().toString(36).slice(2, 18).padEnd(16, '0')
  return `g-${nowMs}-${random}`
}

export function buildLaunchPlan(config, minRttMs, targetServerMs, requestIdFactory = newRequestId) {
  const safe = normalizeSafeConfig(config)
  const offsets = safe.waveMode === WaveMode.Standard
    ? Array.from({ length: safe.runCount }, (_, index) => index * safe.intervalMs)
    : optimizedWaveOffsets(safe.runCount)
  // Optimized mode never stretches the wave by the user interval; only the hard 50ms floor applies.
  const minGapMs = safe.waveMode === WaveMode.Standard
    ? safe.minIntervalMs
    : DEFAULT_MIN_INTERVAL_MS
  enforceMinInterval(offsets, minGapMs)
  const compensationMs = -Math.round(Math.max(0, Number(minRttMs) || 0) / 2) - safe.advanceMs

  return offsets.map((offset, index) => {
    const totalOffset = offset + compensationMs
    return {
      shotIndex: index + 1,
      requestId: requestIdFactory(),
      offsetMs: totalOffset,
      plannedServerMs: targetServerMs + totalOffset
    }
  })
}

export function monotonicNow() {
  try {
    if (typeof performance !== 'undefined' && typeof performance.now === 'function') {
      return performance.now()
    }
  } catch {
    // 回退到墙钟
  }
  return Date.now()
}

export function createClockAnchor() {
  return { monoMs: monotonicNow(), wallMs: Date.now() }
}

export function localMsAt(anchor, monoMs) {
  return anchor.wallMs + (monoMs - anchor.monoMs)
}

export function serverMsAt(calibration, monoMs) {
  return Math.round(localMsAt(calibration.anchor, monoMs) + calibration.offsetMs)
}

export function targetMonoForServerMs(calibration, targetServerMs) {
  return calibration.anchor.monoMs + (targetServerMs - (calibration.anchor.wallMs + calibration.offsetMs))
}

export function buildCalibration({ anchor, offsetMs, minRttMs, source, confidenceMs }) {
  return {
    anchor: anchor || createClockAnchor(),
    offsetMs: Number(offsetMs) || 0,
    minRttMs: Math.max(0, Number(minRttMs) || 0),
    source: source || ClockSource.MinRttDate,
    confidenceMs: Math.max(0, Number(confidenceMs) || 0)
  }
}

export function localFallbackCalibration(anchor) {
  return buildCalibration({
    anchor: anchor || createClockAnchor(),
    offsetMs: 0,
    minRttMs: 0,
    source: ClockSource.LocalFallback,
    confidenceMs: Infinity
  })
}

export function extractMillisecondTimestamp(body) {
  const KEYS = ['server_time', 'serverTime', 'server_ms', 'serverTimeMs', 'timestamp']
  const asMs = (value) => {
    const parsed = typeof value === 'number' ? value : Number(value)
    if (!Number.isFinite(parsed)) return null
    return parsed >= 1_000_000_000_000 && parsed < 10_000_000_000_000 ? parsed : null
  }
  if (!body || typeof body !== 'object') return null
  for (const key of KEYS) {
    const value = asMs(body[key])
    if (value !== null) return value
  }
  if (body.data && typeof body.data === 'object') {
    for (const key of KEYS) {
      const value = asMs(body.data[key])
      if (value !== null) return value
    }
  }
  return null
}

export function parseHttpDateMs(header) {
  if (!header) return null
  const ms = Date.parse(header)
  return Number.isFinite(ms) ? ms : null
}

export function sampleFromProbe(response, anchor) {
  if (!response || !response.startedMono) return null
  const startedMono = response.startedMono
  const headersMono = Number.isFinite(response.headersMono) ? response.headersMono : response.finishedMono
  const finishedMono = Number.isFinite(response.finishedMono) ? response.finishedMono : headersMono
  const rttMs = Math.max(0, headersMono - startedMono)

  const jsonMs = extractMillisecondTimestamp(response.jsonBody)
  if (jsonMs !== null) {
    const localMs = localMsAt(anchor, finishedMono)
    return {
      rttMs,
      offsetMs: jsonMs - localMs,
      resolutionMs: 1,
      dateSecond: null,
      localMidMs: localMs,
      source: ClockSource.JsonMilliseconds
    }
  }

  const dateMs = parseHttpDateMs(response.dateHeader)
  if (dateMs === null) return null
  const dateSecond = Math.floor(dateMs / 1000)
  const serverSecondMs = dateSecond * 1000
  const localMid = startedMono + rttMs / 2
  const localMidMs = localMsAt(anchor, localMid)
  return {
    rttMs,
    offsetMs: serverSecondMs - localMidMs,
    resolutionMs: 1000,
    dateSecond,
    localMidMs,
    source: ClockSource.MinRttDate
  }
}

export function isRateLimitedProbe(response) {
  if (!response) return false
  if (Number(response.statusCode) === 429) return true
  const body = response.jsonBody
  if (!body || typeof body !== 'object') return false
  const code = body.code !== undefined && body.code !== null ? String(body.code) : ''
  if (code === '429' || code.toLowerCase() === 'rate_limited') return true
  const msg = body.msg !== undefined && body.msg !== null ? String(body.msg) : ''
  return msg.includes('请求过于频繁') || msg.includes('触发限流')
}

export function selectMinRttSample(samples, jsonOnly = false) {
  let best = null
  for (const sample of samples || []) {
    if (!sample || !Number.isFinite(sample.rttMs)) continue
    if (jsonOnly && sample.resolutionMs >= 10) continue
    if (!best || sample.rttMs < best.rttMs) best = sample
  }
  return best
}

export function detectSecondEdge(samples) {
  const dated = (samples || [])
    .filter((sample) => sample && sample.dateSecond !== null && sample.dateSecond !== undefined)
    .slice()
    .sort((left, right) => left.localMidMs - right.localMidMs)
  let best = null
  for (let index = 1; index < dated.length; index += 1) {
    const previous = dated[index - 1]
    const current = dated[index]
    if (current.dateSecond !== previous.dateSecond + 1) continue
    const gapMs = Math.max(1, current.localMidMs - previous.localMidMs)
    const boundaryLocalMs = (previous.localMidMs + current.localMidMs) / 2
    const boundaryServerMs = current.dateSecond * 1000
    const estimate = {
      offsetMs: boundaryServerMs - boundaryLocalMs,
      confidenceMs: gapMs / 2,
      boundaryServerMs,
      gapMs
    }
    if (!best || gapMs < best.gapMs) best = estimate
  }
  return best
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, Math.max(0, ms)))
}

async function sleepWithCancel(ms, isCancelled) {
  const deadline = monotonicNow() + Math.max(0, ms)
  while (true) {
    if (isCancelled()) return false
    const remaining = deadline - monotonicNow()
    if (remaining <= 0) return true
    await sleep(Math.min(remaining, 15))
  }
}

async function probeWithBudget(probeFn, budgetMs = 2000) {
  let timer = null
  try {
    return await Promise.race([
      probeFn(),
      new Promise((_, reject) => {
        timer = setTimeout(() => reject(new Error(`对时请求超时（${budgetMs}ms）`)), budgetMs)
      })
    ])
  } finally {
    if (timer) clearTimeout(timer)
  }
}

async function runEdgeCampaign(probeFn, policy, anchor, isCancelled) {
  const MAX_IN_FLIGHT = 4
  const result = {
    samples: [],
    attempts: 0,
    consecutiveFailuresAborted: false,
    rateLimited: false,
    cancelled: false,
    sawJsonMs: false
  }
  let consecutiveFailures = 0
  let stop = false
  const inFlight = new Set()
  const campaignStart = monotonicNow()
  const deadline = campaignStart + policy.edgeProbeDurationMs
  let nextLaunchAt = campaignStart

  const recordFailure = () => {
    if (stop) return
    consecutiveFailures += 1
    if (consecutiveFailures >= policy.maxConsecutiveProbeFailures) {
      result.consecutiveFailuresAborted = true
      stop = true
    }
  }

  const handleResponse = (response) => {
    if (stop) return
    if (!response || response.statusCode < 200 || response.statusCode >= 300) {
      if (response && isRateLimitedProbe(response)) {
        result.rateLimited = true
        stop = true
      } else {
        recordFailure()
      }
      return
    }
    if (isRateLimitedProbe(response)) {
      result.rateLimited = true
      stop = true
      return
    }
    const sample = sampleFromProbe(response, anchor)
    if (!sample) {
      recordFailure()
      return
    }
    consecutiveFailures = 0
    result.samples.push(sample)
    if (sample.resolutionMs < 10) {
      result.sawJsonMs = true
      stop = true
    }
  }

  const launch = () => {
    result.attempts += 1
    nextLaunchAt = monotonicNow() + policy.edgeProbeIntervalMs
    const task = probeWithBudget(probeFn)
      .then((response) => handleResponse(response))
      .catch(() => recordFailure())
      .finally(() => inFlight.delete(task))
    inFlight.add(task)
  }

  while (!stop) {
    if (isCancelled()) {
      result.cancelled = true
      break
    }
    const now = monotonicNow()
    if (now >= deadline) break

    while (
      !stop &&
      inFlight.size < MAX_IN_FLIGHT &&
      monotonicNow() >= nextLaunchAt &&
      monotonicNow() < deadline
    ) {
      launch()
    }

    if (inFlight.size === 0) {
      const waitMs = Math.max(1, Math.min(nextLaunchAt, deadline) - monotonicNow())
      if (!(await sleepWithCancel(waitMs, isCancelled))) {
        result.cancelled = true
        break
      }
      continue
    }

    const wakeAt = inFlight.size >= MAX_IN_FLIGHT
      ? deadline
      : Math.min(nextLaunchAt, deadline)
    const waitMs = Math.max(1, wakeAt - monotonicNow())
    let timer = null
    try {
      await Promise.race([
        ...inFlight,
        new Promise((resolve) => {
          timer = setTimeout(resolve, waitMs)
        })
      ])
    } finally {
      if (timer) clearTimeout(timer)
    }
  }

  if (inFlight.size > 0) {
    await Promise.race([
      Promise.allSettled(Array.from(inFlight)),
      sleep(500)
    ])
  }

  return result
}

async function collectLowFrequency(probeFn, count, spacingMs, anchor, isCancelled, stopOnRateLimit) {
  const samples = []
  let attempts = 0
  for (let index = 0; index < count; index += 1) {
    if (index > 0) {
      const ok = await sleepWithCancel(spacingMs, isCancelled)
      if (!ok) return { attempts, samples, cancelled: true }
    }
    if (isCancelled()) return { attempts, samples, cancelled: true }
    attempts += 1
    let response = null
    try {
      response = await probeWithBudget(probeFn)
    } catch {
      continue
    }
    if (stopOnRateLimit && isRateLimitedProbe(response)) break
    if (!response || response.statusCode < 200 || response.statusCode >= 300) continue
    const sample = sampleFromProbe(response, anchor)
    if (sample) samples.push(sample)
  }
  return { attempts, samples, cancelled: false }
}

function minimumRtt(samples) {
  let best = null
  for (const sample of samples) {
    if (!Number.isFinite(sample.rttMs)) continue
    if (best === null || sample.rttMs < best) best = sample.rttMs
  }
  return best
}

export async function calibrateMain(probeFn, rawPolicy = {}, options = {}) {
  const policy = normalizeTimeSyncPolicy(rawPolicy)
  const anchor = options.anchor || createClockAnchor()
  const isCancelled = options.isCancelled || (() => false)
  let attempts = 0
  const samples = []
  let edgeEstimate = null
  let edgeDegradedRateLimited = false
  let edgeDegradedConsecutiveFailures = false
  let edgeProbeAttempts = 0
  let edgeProbeSamples = 0
  let edgeDegradationReason = null
  let cancelled = false
  let sawJsonMs = false

  if (policy.enableEdgeProbing) {
    const campaign = await runEdgeCampaign(probeFn, policy, anchor, isCancelled)
    attempts += campaign.attempts
    edgeProbeAttempts = campaign.attempts
    edgeProbeSamples = campaign.samples.length
    samples.push(...campaign.samples)
    edgeDegradedRateLimited = campaign.rateLimited
    edgeDegradedConsecutiveFailures = campaign.consecutiveFailuresAborted
    cancelled = campaign.cancelled
    sawJsonMs = campaign.sawJsonMs
    if (cancelled) {
      edgeDegradationReason = '任务已取消，边沿探测中止'
    } else if (campaign.rateLimited) {
      edgeDegradationReason = '遇到 HTTP 429/限流响应，已立即中止跨秒边沿探测'
    } else if (campaign.consecutiveFailuresAborted) {
      edgeDegradationReason = `连续 ${policy.maxConsecutiveProbeFailures} 次探测异常响应，已中止跨秒边沿探测`
    } else if (!sawJsonMs) {
      edgeEstimate = detectSecondEdge(samples)
      if (!edgeEstimate) {
        edgeDegradationReason =
          `完成 ${edgeProbeAttempts} 次探测（有效时间样本 ${edgeProbeSamples} 个）但未捕捉到 HTTP Date 秒跳变`
      }
    }
  } else {
    edgeDegradationReason = '配置关闭 enable_edge_probing，未执行跨秒边沿探测'
  }

  const needLowFrequency =
    !policy.enableEdgeProbing ||
    sawJsonMs ||
    edgeDegradedRateLimited ||
    edgeDegradedConsecutiveFailures ||
    (samples.length === 0 && !cancelled)

  if (needLowFrequency && !cancelled) {
    const jsonSampleCount = Math.max(1, samples.filter((sample) => sample.resolutionMs < 10).length)
    const targetSamples = policy.enableEdgeProbing && samples.length > 0
      ? Math.max(1, policy.mainSampleCount - jsonSampleCount)
      : policy.mainSampleCount
    const spacing = policy.enableEdgeProbing ? policy.fallbackSpacingMs : policy.sampleSpacingMs
    const low = await collectLowFrequency(
      probeFn,
      targetSamples,
      spacing,
      anchor,
      isCancelled,
      policy.enableEdgeProbing && (samples.length === 0 || edgeDegradedRateLimited)
    )
    attempts += low.attempts
    cancelled = cancelled || low.cancelled
    samples.push(...low.samples)
  }

  const successfulSamples = samples.length
  const minRttMs = minimumRtt(samples)
  const jsonSample = selectMinRttSample(samples, true)
  let offsetMs = 0
  let selectedRtt = null
  let source = ClockSource.LocalFallback
  let confidenceMs = Infinity

  if (jsonSample) {
    offsetMs = jsonSample.offsetMs
    selectedRtt = jsonSample.rttMs
    source = ClockSource.JsonMilliseconds
    confidenceMs = Math.max(1, 1 + jsonSample.rttMs / 2)
  } else if (edgeEstimate) {
    offsetMs = edgeEstimate.offsetMs
    selectedRtt = minRttMs
    source = ClockSource.EdgeProbe
    confidenceMs = edgeEstimate.confidenceMs
  } else {
    const sample = selectMinRttSample(samples, false)
    if (sample) {
      offsetMs = sample.offsetMs
      selectedRtt = sample.rttMs
      source = ClockSource.MinRttDate
      confidenceMs = Math.max(500, sample.resolutionMs / 2 + sample.rttMs / 2)
    }
  }

  const calibration = source === ClockSource.LocalFallback
    ? localFallbackCalibration(anchor)
    : buildCalibration({
      anchor,
      offsetMs,
      minRttMs: minRttMs === null ? 0 : minRttMs,
      source,
      confidenceMs
    })

  return {
    calibration,
    diagnostics: {
      source,
      attempts,
      successfulSamples,
      minRttMs,
      selectedSampleRttMs: selectedRtt,
      offsetMs,
      confidenceMs,
      edgeDetected: Boolean(edgeEstimate),
      edgeProbeEnabled: policy.enableEdgeProbing,
      edgeProbeAttempts,
      edgeProbeSamples,
      edgeBoundaryServerMs: edgeEstimate ? edgeEstimate.boundaryServerMs : null,
      edgeGapMs: edgeEstimate ? edgeEstimate.gapMs : null,
      edgeDegradationReason,
      edgeDegradedRateLimited,
      edgeDegradedConsecutiveFailures,
      cancelled
    }
  }
}

function keepReview(current, reason) {
  return {
    calibration: current,
    updated: false,
    observedRttMs: null,
    observedOffsetMs: null,
    reason
  }
}

export async function reviewClock(current, probeFn, rawPolicy = {}, options = {}) {
  const policy = normalizeTimeSyncPolicy(rawPolicy)
  if (options.isCancelled && options.isCancelled()) {
    return keepReview(current, '已取消临近复核')
  }
  const anchor = createClockAnchor()
  let response = null
  try {
    response = await probeWithBudget(probeFn)
  } catch (error) {
    return keepReview(current, `复核请求失败: ${error.message || error}`)
  }
  if (!response || isRateLimitedProbe(response) || response.statusCode < 200 || response.statusCode >= 300) {
    const status = response ? response.statusCode : '无响应'
    return keepReview(current, `复核响应异常，保留主校准: HTTP ${status}`)
  }
  const sample = sampleFromProbe(response, anchor)
  if (!sample) return keepReview(current, '复核响应缺少可用时间字段')

  const baselineRtt = current.minRttMs
  if (baselineRtt > 0 && sample.rttMs >= baselineRtt * policy.reviewMaxRttFactor) {
    return {
      calibration: current,
      updated: false,
      observedRttMs: sample.rttMs,
      observedOffsetMs: sample.offsetMs,
      reason: `复核 RTT ${sample.rttMs.toFixed(1)}ms 超过 ${policy.reviewMaxRttFactor}x 基准，丢弃拥堵样本`
    }
  }

  const currentConfidence = current.source === ClockSource.LocalFallback ? 0 : current.confidenceMs
  const uncertainty = sample.resolutionMs / 2 + currentConfidence
  const requiredChange = policy.reviewOffsetThresholdMs + uncertainty
  const delta = Math.abs(sample.offsetMs - current.offsetMs)
  if (delta <= requiredChange) {
    return {
      calibration: current,
      updated: false,
      observedRttMs: sample.rttMs,
      observedOffsetMs: sample.offsetMs,
      reason: `偏移变化 ${delta.toFixed(1)}ms 未超过含时间分辨率的不确定阈值 ${requiredChange.toFixed(1)}ms`
    }
  }

  const minRttMs = baselineRtt > 0 ? Math.min(baselineRtt, sample.rttMs) : sample.rttMs
  return {
    calibration: buildCalibration({
      anchor,
      offsetMs: sample.offsetMs,
      minRttMs,
      source: sample.source,
      confidenceMs: sample.resolutionMs / 2 + sample.rttMs / 2
    }),
    updated: true,
    observedRttMs: sample.rttMs,
    observedOffsetMs: sample.offsetMs,
    reason: `复核偏移变化 ${delta.toFixed(1)}ms，已修正`
  }
}

export async function bootstrapClock(probeFn, options = {}) {
  const anchor = createClockAnchor()
  let response = null
  try {
    response = await probeWithBudget(probeFn)
  } catch {
    return null
  }
  if (!response || isRateLimitedProbe(response) || response.statusCode < 200 || response.statusCode >= 300) {
    return null
  }
  const sample = sampleFromProbe(response, anchor)
  if (!sample) return null
  return buildCalibration({
    anchor,
    offsetMs: sample.offsetMs,
    minRttMs: sample.rttMs,
    source: sample.source,
    confidenceMs: sample.resolutionMs / 2 + sample.rttMs / 2
  })
}
