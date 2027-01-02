import test from 'node:test'
import assert from 'node:assert/strict'
import { ENDPOINTS } from '../src/services/constants.js'
import {
  ClockSource,
  DEFAULT_MIN_INTERVAL_MS,
  MAX_RUN_COUNT,
  TerminalReason,
  WaveMode,
  buildLaunchPlan,
  calibrateMain,
  classifyBusinessResponse,
  createClockAnchor,
  detectSecondEdge,
  effectiveIntervalMs,
  localMsAt,
  monotonicNow,
  normalizeSafeConfig,
  optimizedWaveOffsets,
  reviewClock,
  selectMinRttSample
} from '../src/services/grabCore.js'
import { runGrabEngine } from '../src/services/grabEngine.js'

const testCrypto = {
  prepare: (raw) => ({ raw }),
  finalize: (prepared, overrides) => ({ ...prepared.raw, ...overrides }),
  decrypt: (data2) => data2
}

function probeMeta(extra = {}) {
  return {
    statusCode: 200,
    header: { Date: new Date().toUTCString() },
    data: { server_time: Date.now() },
    ...extra
  }
}

function exchangeMeta(msg, result = '0') {
  return {
    statusCode: 200,
    header: { Date: new Date().toUTCString() },
    data: { data2: JSON.stringify({ result, msg }) }
  }
}

function makeTransport(exchangeHandler) {
  const calls = []
  const transport = {
    request(path, payload, options) {
      if (path === ENDPOINTS.query) {
        return {
          promise: Promise.resolve(probeMeta()),
          abort() {}
        }
      }
      calls.push({ at: Date.now(), payload, options })
      return exchangeHandler(calls.length - 1, payload, options)
    }
  }
  return { transport, calls }
}

function baseOptions(transport, overrides = {}) {
  return {
    accountId: 'account-a',
    credentials: {
      loginName: '13800138000',
      userId: 'user-1',
      sesId: 'ses-1',
      exchangeId: '10'
    },
    runCount: 3,
    intervalMs: 150,
    waveMode: 'standard',
    targetServerMs: Date.now() + 250,
    timeSync: {
      enableEdgeProbing: false,
      mainSampleCount: 3,
      sampleSpacingMs: 10,
      fallbackSpacingMs: 10
    },
    timeline: {
      mainSyncStartBeforeMs: 60000,
      reviewSyncStartBeforeMs: 15000,
      prewarmStartBeforeMs: 5000,
      prepareBeforeMs: 2000
    },
    crypto: testCrypto,
    transport,
    onLog: () => {},
    ...overrides
  }
}

test('波次排班前密后疏且 10/20 枪相邻间隔严格非递减', () => {
  const expectedDense = [-50, 50, 150, 250, 350, 450, 550, 650, 750, 850]
  assert.deepEqual(optimizedWaveOffsets(10), expectedDense)
  assert.ok(optimizedWaveOffsets(10)[9] - optimizedWaveOffsets(10)[0] <= 1000)
  for (const count of [10, 20]) {
    const offsets = optimizedWaveOffsets(count)
    assert.equal(offsets.length, count)
    assert.deepEqual(offsets.slice(0, 10), expectedDense)
    const gaps = offsets.slice(1).map((value, index) => value - offsets[index])
    assert.ok(gaps.every((gap) => gap >= 100))
    for (let index = 1; index < gaps.length; index += 1) {
      assert.ok(gaps[index] >= gaps[index - 1], `gaps=${gaps}`)
    }
    if (count === 20) {
      assert.deepEqual(
        offsets.slice(10),
        [1100, 1450, 1950, 2450, 2950, 3450, 3950, 4450, 4950, 5450]
      )
    }
  }
})

test('运行次数上限 50、硬性最小间隔 50ms，优化模式不受用户间隔拉长', () => {
  assert.equal(MAX_RUN_COUNT, 50)
  assert.equal(DEFAULT_MIN_INTERVAL_MS, 50)

  const clamped = normalizeSafeConfig({
    waveMode: 'standard',
    runCount: 999,
    intervalMs: 1,
    minIntervalMs: 0
  })
  assert.equal(clamped.runCount, 50)
  assert.equal(clamped.minIntervalMs, 50)
  assert.equal(clamped.intervalMs, 50)
  const standardPlan = buildLaunchPlan({
    waveMode: 'standard',
    runCount: 3,
    intervalMs: 10,
    minIntervalMs: 1
  }, 0, 0, () => 'id')
  assert.deepEqual(standardPlan.map((item) => item.offsetMs), [0, 50, 100])

  const optimizedPlan = buildLaunchPlan({
    waveMode: 'optimized',
    runCount: 4,
    intervalMs: 900,
    minIntervalMs: 900
  }, 0, 0, () => 'id')
  assert.deepEqual(optimizedPlan.map((item) => item.offsetMs), [-50, 50, 150, 250])
  assert.equal(effectiveIntervalMs(WaveMode.Optimized, 900), 100)
  assert.equal(effectiveIntervalMs(WaveMode.Standard, 900), 900)
})

test('999992 每天最多兑换识别为 limit_reached 终态', () => {
  const outcome = classifyBusinessResponse({
    result: '999992',
    msg: '对不起，实名用户每天最多兑换1次绿色出行抵扣券'
  })
  assert.deepEqual(outcome, {
    kind: 'terminal',
    reason: TerminalReason.LimitReached,
    code: '999992',
    msg: '对不起，实名用户每天最多兑换1次绿色出行抵扣券'
  })
  assert.equal(classifyBusinessResponse({ msg: '系统繁忙' }).kind, 'retryable')
  assert.equal(classifyBusinessResponse({ msg: '已抢完' }).reason, TerminalReason.SoldOut)
  assert.equal(classifyBusinessResponse({ msg: '触发风控' }).reason, TerminalReason.RiskControlled)
  assert.equal(classifyBusinessResponse({ msg: '登录失效，请重新登录' }).reason, TerminalReason.SessionExpired)
})

test('最小 RTT 样本选择与 HTTP Date 跨秒边沿识别', () => {
  const samples = [
    { rttMs: 100, offsetMs: 1, resolutionMs: 1000 },
    { rttMs: 5, offsetMs: 2, resolutionMs: 1000 },
    { rttMs: 50, offsetMs: 3, resolutionMs: 1000 }
  ]
  assert.equal(selectMinRttSample(samples).rttMs, 5)

  const edge = detectSecondEdge([
    { dateSecond: 100, localMidMs: 10000, resolutionMs: 1000 },
    { dateSecond: 101, localMidMs: 10060, resolutionMs: 1000 }
  ])
  assert.ok(edge)
  assert.equal(edge.boundaryServerMs, 101000)
  assert.equal(edge.gapMs, 60)
  assert.equal(edge.confidenceMs, 30)
  assert.ok(Math.abs(edge.offsetMs - 90970) < 0.001)
})

test('边沿探测遇到 429 立即中止并降级到低频最小 RTT 采样', async () => {
  let calls = 0
  const result = await calibrateMain(async () => {
    calls += 1
    const started = monotonicNow()
    if (calls === 1) {
      return {
        statusCode: 429,
        dateHeader: '',
        jsonBody: null,
        startedMono: started,
        headersMono: started + 1,
        finishedMono: started + 1
      }
    }
    return {
      statusCode: 200,
      dateHeader: new Date().toUTCString(),
      jsonBody: { server_time: Date.now() },
      startedMono: started,
      headersMono: started + 1,
      finishedMono: started + 1
    }
  }, {
    enableEdgeProbing: true,
    edgeProbeIntervalMs: 10,
    edgeProbeDurationMs: 100,
    mainSampleCount: 3,
    fallbackSpacingMs: 10
  })

  assert.equal(result.diagnostics.edgeDegradedRateLimited, true)
  assert.ok(result.diagnostics.edgeDegradationReason.includes('429'))
  assert.equal(result.calibration.source, ClockSource.JsonMilliseconds)
  assert.ok(calls <= 4, `429 should stop edge probing immediately, calls=${calls}`)
})

test('边沿探测正常捕捉 HTTP Date 跨秒跳变并获得 EdgeProbe 校准', async () => {
  const anchor = createClockAnchor()
  const fraction = Date.now() % 1000
  const simulatedOffset = 850 - fraction
  const result = await calibrateMain(async () => {
    const started = monotonicNow()
    const serverMs = localMsAt(anchor, started) + simulatedOffset
    return {
      statusCode: 200,
      dateHeader: new Date(serverMs).toUTCString(),
      jsonBody: null,
      startedMono: started,
      headersMono: started + 5,
      finishedMono: started + 5
    }
  }, {
    enableEdgeProbing: true,
    edgeProbeIntervalMs: 30,
    edgeProbeDurationMs: 260,
    mainSampleCount: 3,
    fallbackSpacingMs: 20
  }, { anchor })

  assert.equal(result.diagnostics.source, ClockSource.EdgeProbe)
  assert.equal(result.diagnostics.edgeDetected, true)
  assert.ok(result.diagnostics.edgeBoundaryServerMs !== null)
  assert.ok(result.diagnostics.edgeGapMs <= 80)
  assert.ok(result.diagnostics.confidenceMs <= 40)
  assert.ok(Math.abs(result.calibration.offsetMs - simulatedOffset) < 80)
})

test('临近复核遇高延迟样本直接丢弃并沿用主校准', async () => {
  const anchor = createClockAnchor()
  const current = {
    anchor,
    offsetMs: 100,
    minRttMs: 10,
    source: ClockSource.MinRttDate,
    confidenceMs: 30
  }
  const review = await reviewClock(current, async () => {
    const started = monotonicNow()
    return {
      statusCode: 200,
      dateHeader: new Date().toUTCString(),
      jsonBody: null,
      startedMono: started,
      headersMono: started + 90,
      finishedMono: started + 90
    }
  }, {
    reviewMaxRttFactor: 1.5,
    reviewOffsetThresholdMs: 25
  })

  assert.equal(review.updated, false)
  assert.equal(review.calibration.offsetMs, 100)
  assert.ok(review.reason.includes('丢弃拥堵样本'))
})

test('第一枪耗时 900ms 时第二、三枪仍按计划发射', async () => {
  let firstResolvedAt = 0
  const { transport, calls } = makeTransport((index) => {
    if (index === 0) {
      return {
        promise: new Promise((resolve) => {
          setTimeout(() => {
            firstResolvedAt = Date.now()
            resolve(exchangeMeta('系统繁忙', '1'))
          }, 900)
        }),
        abort() {}
      }
    }
    return {
      promise: Promise.resolve(exchangeMeta('系统繁忙', '1')),
      abort() {}
    }
  })

  const run = runGrabEngine(baseOptions(transport, { runCount: 3 }))
  const summary = await run.promise

  assert.equal(summary.sentShots, 3)
  assert.equal(calls.length, 3)
  assert.ok(calls[1].at - calls[0].at >= 130)
  assert.ok(calls[2].at - calls[1].at >= 130)
  assert.ok(calls[2].at < firstResolvedAt, '第二、三枪必须早于第一枪响应发出')
})

test('中签熔断后取消后续排班，并在 1.5s 宽限期后 abort 慢请求', async () => {
  let abortCount = 0
  let rejectSlow = null
  const { transport, calls } = makeTransport((index) => {
    if (index === 0) {
      return {
        promise: new Promise((_, reject) => {
          rejectSlow = reject
        }),
        abort() {
          abortCount += 1
          rejectSlow(new Error('aborted'))
        }
      }
    }
    return {
      promise: Promise.resolve(exchangeMeta('兑换成功', '0')),
      abort() {}
    }
  })
  const logs = []
  const startedAt = Date.now()
  const run = runGrabEngine(baseOptions(transport, {
    runCount: 4,
    inflightGraceMs: 1500,
    onLog: (message) => logs.push(message)
  }))
  const summary = await run.promise
  const elapsed = Date.now() - startedAt

  assert.equal(calls.length, 2)
  assert.equal(summary.sentShots, 2)
  assert.equal(summary.cancelledShots, 2)
  assert.equal(summary.successCount, 1)
  assert.equal(summary.breakerReason, TerminalReason.SuccessTargetReached)
  assert.ok(abortCount >= 1)
  assert.ok(elapsed >= 1400 && elapsed < 4000, `elapsed=${elapsed}`)
  assert.ok(logs.some((line) => line.includes('cancelled_in_flight=1') && line.includes('abort')))
})

test('999992 每日限购终态立即熔断并取消剩余枪次', async () => {
  const { transport, calls } = makeTransport(() => ({
    promise: Promise.resolve(exchangeMeta(
      '对不起，实名用户每天最多兑换1次绿色出行抵扣券',
      '999992'
    )),
    abort() {}
  }))
  const run = runGrabEngine(baseOptions(transport, { runCount: 4 }))
  const summary = await run.promise

  assert.equal(calls.length, 1)
  assert.equal(summary.sentShots, 1)
  assert.equal(summary.cancelledShots, 3)
  assert.equal(summary.breakerReason, TerminalReason.LimitReached)
})

test('并发两枪同时成功生成两个独立成功事件与唯一 request_id', async () => {
  const successes = []
  const { transport, calls } = makeTransport(() => ({
    promise: Promise.resolve(exchangeMeta('兑换成功', '0')),
    abort() {}
  }))
  const run = runGrabEngine(baseOptions(transport, {
    runCount: 2,
    targetSuccesses: 2,
    onSuccess: (event) => successes.push(event)
  }))
  const summary = await run.promise

  assert.equal(calls.length, 2)
  assert.equal(summary.successCount, 2)
  assert.equal(successes.length, 2)
  assert.equal(new Set(successes.map((item) => item.requestId)).size, 2)
  assert.equal(summary.breakerReason, TerminalReason.SuccessTargetReached)
  for (const success of successes) {
    assert.equal(success.waveMode, 'standard')
    assert.equal(success.runCount, 2)
    assert.equal(success.intervalMs, 150)
    assert.equal(success.advanceMs, 0)
    assert.ok(success.shotIndex >= 1)
    assert.equal(typeof success.rttMs, 'number')
  }
})

test('优化模式成功事件携带策略字段且忽略用户间隔', async () => {
  const successes = []
  const { transport } = makeTransport(() => ({
    promise: Promise.resolve(exchangeMeta('兑换成功', '0')),
    abort() {}
  }))
  const run = runGrabEngine(baseOptions(transport, {
    waveMode: 'optimized',
    runCount: 3,
    intervalMs: 900,
    minIntervalMs: 900,
    targetSuccesses: 1,
    onSuccess: (event) => successes.push(event)
  }))
  const summary = await run.promise

  assert.equal(summary.successCount, 1)
  assert.equal(successes.length, 1)
  assert.equal(successes[0].waveMode, 'optimized')
  assert.equal(successes[0].runCount, 3)
  assert.equal(successes[0].intervalMs, 100)
  assert.equal(successes[0].advanceMs, 0)
  assert.equal(successes[0].shotIndex, 1)
  assert.equal(typeof successes[0].rttMs, 'number')
})

test('标准固定间隔与 RTT 单程提前量补偿（50ms 硬下限）', () => {
  const plan = buildLaunchPlan({
    waveMode: 'standard',
    runCount: 4,
    intervalMs: 100,
    minIntervalMs: 1,
    advanceMs: 20
  }, 100, 1_700_000_000_000, () => 'id')
  const gaps = plan.slice(1).map((item, index) => item.offsetMs - plan[index].offsetMs)
  assert.deepEqual(gaps, [100, 100, 100])
  assert.deepEqual(plan.map((item) => item.offsetMs), [-70, 30, 130, 230])
})

test('statsService 上报带平台标识、面额 exchange_id，并透传策略过滤身份信息', async () => {
  const requests = []
  globalThis.uni = {
    getStorageSync: () => ({}),
    setStorageSync: () => {},
    request: (options) => {
      requests.push(options)
      options.success({ data: { code: 0, data: { online: 3 } } })
    }
  }
  const { reportGrab, reportOnline, reportOffline, REPORT_PLATFORM } = await import('../src/services/statsService.js')
  assert.equal(REPORT_PLATFORM, 'miniapp')
  await reportGrab('10', 'account-key', 'g-123', {
    wave_mode: 'optimized',
    run_count: 10,
    interval_ms: 100,
    advance_ms: 0,
    shot_index: 2,
    rtt_ms: 88.5,
    login_name: '13800138000',
    user_id: 'user-1',
    ses_id: 'ses-1'
  })
  await reportOnline('open', 'account-key')
  await reportOffline('account-key')
  assert.equal(requests.length, 3)

  const payload = requests[0].data
  assert.equal(payload.exchange_id, '10')
  assert.equal(payload.request_id, 'g-123')
  assert.equal(payload.platform, 'miniapp')
  assert.equal(payload.wave_mode, 'optimized')
  assert.equal(payload.run_count, 10)
  assert.equal(payload.interval_ms, 100)
  assert.equal(payload.advance_ms, 0)
  assert.equal(payload.shot_index, 2)
  assert.equal(payload.rtt_ms, 88.5)
  assert.equal(payload.login_name, undefined)
  assert.equal(payload.user_id, undefined)
  assert.equal(payload.ses_id, undefined)

  assert.equal(requests[1].data.action, 'open')
  assert.equal(requests[1].data.platform, 'miniapp')
  assert.equal(requests[1].data.exchange_id, undefined)
  assert.equal(requests[2].data.action, 'close')
  assert.equal(requests[2].data.platform, 'miniapp')

  // 三种面额均原样携带 exchange_id，服务端可按 by_type 细分
  for (const exchangeId of ['9', '10', '11']) {
    await reportGrab(exchangeId, '', `g-${exchangeId}`)
    const el = requests[requests.length - 1].data
    assert.equal(el.exchange_id, exchangeId)
    assert.equal(el.platform, 'miniapp')
  }
})
