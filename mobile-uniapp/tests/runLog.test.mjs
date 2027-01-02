import test from 'node:test'
import assert from 'node:assert/strict'
import { ENDPOINTS } from '../src/services/constants.js'
import {
  RunLogSession,
  RunLogOperationError,
  clockFromInfo,
  createRunLogSession,
  formatTargetServerTime,
  getRunLogUploadButtonState,
  latestRunLogSummary,
  listRecentRunLogs,
  loadRunLogEnvelope,
  newRunId,
  sanitizeRecordValue,
  saveRunLogRecord,
  uploadSavedRunLog,
  cleanupOldRunLogs
} from '../src/services/runLog.js'
import {
  RunLogUploadError,
  reloadStatsConfig,
  uploadRunLog
} from '../src/services/statsService.js'
import { runGrabEngine } from '../src/services/grabEngine.js'
import { TerminalReason } from '../src/services/grabCore.js'

const ANON_CLIENT_ID = 'anon-device-1234567890abcdef'
const DEFAULT_STATS_BASE = 'https://stats.example'

const testCrypto = {
  prepare: (raw) => ({ raw }),
  finalize: (prepared, overrides) => ({ ...prepared.raw, ...overrides }),
  decrypt: (data2) => data2
}

function probeMeta(extra = {}) {
  return {
    statusCode: 200,
    header: { Date: new Date().toUTCString() },
    data: { server_time: Date.now(), data2: JSON.stringify({ result: '0' }), ...extra }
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
        return { promise: Promise.resolve(probeMeta()), abort() {} }
      }
      calls.push({ at: Date.now(), payload, options })
      return exchangeHandler(calls.length - 1, payload, options)
    }
  }
  return { transport, calls }
}

function baseOptions(transport, overrides = {}) {
  return {
    accountId: 'account-secret-id',
    credentials: {
      loginName: '13800138000',
      userId: 'user-secret-001',
      sesId: 'ses-secret-abcdef',
      exchangeId: '10'
    },
    runCount: 2,
    intervalMs: 50,
    waveMode: 'standard',
    targetServerMs: Date.now() + 150,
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
    runLog: { clientId: ANON_CLIENT_ID },
    ...overrides
  }
}

function successUploadHandler(options) {
  const runId = options.data && options.data.run_id ? options.data.run_id : ''
  options.success({
    statusCode: 200,
    data: {
      code: 0,
      message: 'success',
      data: {
        upload_id: 'ul-test-001',
        run_id: runId,
        uploaded_at: '2027-01-02T04:05:06.000Z'
      }
    }
  })
}

function createMockUni(options = {}) {
  const files = new Map()
  const storage = new Map()
  const config = options.config || {
    statsApiBase: DEFAULT_STATS_BASE,
    clientId: ANON_CLIENT_ID
  }
  storage.set('auto_ticket_config', { ...config })
  const requests = []
  let requestHandler = options.requestHandler || successUploadHandler
  const fsm = {
    mkdir(params = {}) {
      if (typeof params.success === 'function') params.success({})
    },
    writeFile(params = {}) {
      if (typeof params.fail === 'function' && !params.filePath) {
        params.fail({ errMsg: 'invalid path' })
        return
      }
      files.set(params.filePath, String(params.data))
      if (typeof params.success === 'function') params.success({})
    },
    readFile(params = {}) {
      if (!files.has(params.filePath)) {
        if (typeof params.fail === 'function') params.fail({ errMsg: 'no such file' })
        return
      }
      if (typeof params.success === 'function') params.success({ data: files.get(params.filePath) })
    },
    rename(params = {}) {
      if (!files.has(params.oldPath)) {
        if (typeof params.fail === 'function') params.fail({ errMsg: 'no such file' })
        return
      }
      const content = files.get(params.oldPath)
      files.delete(params.oldPath)
      files.set(params.newPath, content)
      if (typeof params.success === 'function') params.success({})
    },
    unlink(params = {}) {
      if (!files.has(params.filePath)) {
        if (typeof params.fail === 'function') params.fail({ errMsg: 'no such file' })
        return
      }
      files.delete(params.filePath)
      if (typeof params.success === 'function') params.success({})
    },
    readdir(params = {}) {
      const prefix = `${params.dirPath}/`
      const names = []
      for (const filePath of files.keys()) {
        if (filePath.startsWith(prefix)) {
          const rest = filePath.slice(prefix.length)
          if (!rest.includes('/')) names.push(rest)
        }
      }
      if (typeof params.success === 'function') params.success({ files: names })
    }
  }
  const uniMock = {
    env: { USER_DATA_PATH: '/mock_user_data' },
    getStorageSync(key) {
      return storage.has(key) ? storage.get(key) : ''
    },
    setStorageSync(key, value) {
      storage.set(key, value)
    },
    removeStorageSync(key) {
      storage.delete(key)
    },
    request(opts) {
      requests.push(opts)
      requestHandler(opts, requests.length - 1)
    }
  }
  if (options.fs !== false) {
    uniMock.getFileSystemManager = () => fsm
  }
  globalThis.uni = uniMock
  reloadStatsConfig()
  return {
    uni: uniMock,
    files,
    storage,
    requests,
    setRequestHandler(fn) {
      requestHandler = fn
    }
  }
}

function makeRecord(runId, summaryOverrides = {}) {
  const session = new RunLogSession({
    runId,
    appVersion: '2.0.1',
    config: { exchange_id: '10', run_count: 3, interval_ms: 100, wave_mode: 'standard' },
    targetServerTime: { iso: '2027-01-02T12:00:00.000+08:00', unixMs: 1798862400000 },
    clientId: ANON_CLIENT_ID,
    sensitiveLiterals: ['13800138000', 'user-secret-001', 'ses-secret-abcdef']
  })
  session.recordShot({
    shotIndex: 1,
    plannedLaunchUnixMs: 1798862400000,
    actualLaunchUnixMs: 1798862400002,
    estimatedServerArrivalUnixMs: 1798862400030,
    rttMs: 45.5,
    responseDate: 'Sat, 02 Jan 2027 04:00:00 GMT',
    businessCode: '0',
    businessMsg: '兑换成功',
    outcome: { kind: 'success' },
    circuitBreakerTripped: true,
    error: null
  })
  session.recordEvent('info', 'engine', 'test event')
  return session.finish({
    plannedShots: 3,
    sentShots: 1,
    cancelledShots: 2,
    successCount: 1,
    breakerReason: 'success_target_reached',
    cancelledByCaller: false,
    clock: {
      source: 'json_milliseconds',
      offsetMs: 12.5,
      minRttMs: 45.5,
      confidenceMs: 23.75,
      probeSuccessCount: 4
    },
    prewarmSuccess: true,
    prewarmError: null,
    ...summaryOverrides
  })
}

async function waitFor(predicate, timeoutMs = 1000) {
  const deadline = Date.now() + timeoutMs
  while (Date.now() < deadline) {
    if (predicate()) return true
    await new Promise((resolve) => setTimeout(resolve, 2))
  }
  return predicate()
}

// ==================== 采集 ====================

test('正常任务生成完整 schema_version=1 运行日志 JSON 并自动落盘', async () => {
  const env = createMockUni()
  const { transport } = makeTransport(() => ({
    promise: Promise.resolve(exchangeMeta('系统繁忙', '1')),
    abort() {}
  }))
  const run = runGrabEngine(baseOptions(transport, {
    runCount: 2,
    intervalMs: 50,
    runLog: { clientId: ANON_CLIENT_ID }
  }))
  const summary = await run.promise
  assert.ok(summary.runLogRecord, 'engine summary should carry runLogRecord')
  await summary.runLogSaved

  const record = summary.runLogRecord
  assert.equal(record.schema_version, 1)
  assert.match(record.run_id, /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/)
  assert.equal(record.app_version, '2.0.2')
  assert.equal(record.platform, 'miniapp')
  assert.ok(record.started_at.endsWith('Z'))
  assert.ok(record.finished_at.endsWith('Z'))
  assert.ok(record.started_at_unix_ms > 0)
  assert.ok(record.finished_at_unix_ms >= record.started_at_unix_ms)
  assert.match(
    record.target_server_time,
    /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}[+-]\d{2}:\d{2}$/
  )
  assert.ok(Number.isFinite(record.target_server_time_unix_ms))
  assert.equal(record.client_id, ANON_CLIENT_ID)
  assert.deepEqual(record.config, {
    exchange_id: '10',
    run_count: 2,
    interval_ms: 50,
    wave_mode: 'standard'
  })
  // 来自真实校时结果，无缺失值假 0
  assert.equal(record.clock.source, 'json_milliseconds')
  assert.ok(Number.isFinite(record.clock.offset_ms))
  assert.ok(Number.isFinite(record.clock.min_rtt_ms))
  assert.ok(Number.isFinite(record.clock.confidence_ms))
  assert.ok(record.clock.probe_success_count >= 3)
  assert.equal(record.connection.prewarm_success, true)
  assert.equal(record.connection.prewarm_error, null)
  assert.deepEqual(record.summary, {
    planned_shots: 2,
    sent_shots: 2,
    cancelled_shots: 0,
    success_count: 0,
    breaker_reason: null,
    cancelled_by_caller: false
  })
  assert.equal(record.shots.length, 2)
  assert.equal(record.shots[0].shot_index, 1)
  assert.equal(record.shots[1].shot_index, 2)
  assert.equal(typeof record.shots[0].planned_launch_unix_ms, 'number')
  assert.equal(typeof record.shots[0].actual_launch_unix_ms, 'number')
  assert.equal(typeof record.shots[0].estimated_server_arrival_unix_ms, 'number')
  assert.equal(typeof record.shots[0].rtt_ms, 'number')
  assert.equal(typeof record.shots[0].response_date, 'string')
  assert.equal(record.shots[0].business_code, '1')
  assert.equal(record.shots[0].business_msg, '系统繁忙')
  assert.deepEqual(record.shots[0].outcome, { kind: 'retryable' })
  assert.equal(record.shots[0].circuit_breaker_tripped, false)
  assert.equal(record.shots[0].error, null)
  assert.equal('raw_response' in record.shots[0], false)
  assert.equal('accountId' in record.shots[0], false)
  assert.equal('account_id' in record.shots[0], false)
  assert.equal('request_id' in record.shots[0], false)

  const eventTypes = new Set(record.events.map((event) => event.type))
  for (const expectedType of ['timeline', 'clock_sync', 'prewarm', 'prepare', 'shot']) {
    assert.ok(eventTypes.has(expectedType), `missing event type: ${expectedType}`)
  }
  for (const event of record.events) {
    assert.ok(event.timestamp.endsWith('Z'))
    assert.equal(typeof event.timestamp_unix_ms, 'number')
    assert.equal(typeof event.level, 'string')
    assert.equal(typeof event.type, 'string')
    assert.equal(typeof event.message, 'string')
    assert.ok(event.message.length <= 501)
  }

  const raw = JSON.stringify(record)
  for (const secret of ['13800138000', 'user-secret-001', 'ses-secret-abcdef', 'account-secret-id']) {
    assert.equal(raw.includes(secret), false, `identity leaked: ${secret}`)
  }

  // 自动落盘到 run_logs/<run_id>.json，重启可读
  const filePath = `/mock_user_data/run_logs/${record.run_id}.json`
  assert.ok(env.files.has(filePath))
  const envelope = await loadRunLogEnvelope(record.run_id)
  assert.ok(envelope)
  assert.equal(envelope.upload, null)
  assert.deepEqual(envelope.record, record)
})

test('每次任务生成唯一 UUID v4 run_id', () => {
  const ids = new Set()
  for (let index = 0; index < 50; index += 1) {
    const id = newRunId()
    assert.match(id, /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/)
    ids.add(id)
  }
  assert.equal(ids.size, 50)
})

test('shot 全量采集：熔断后剩余排班记录为 cancelled_before_send，缺失字段保持 null', async () => {
  createMockUni()
  const { transport } = makeTransport((index) => {
    if (index === 0) {
      return { promise: Promise.resolve(exchangeMeta('兑换成功', '0')), abort() {} }
    }
    return { promise: Promise.resolve(exchangeMeta('系统繁忙', '1')), abort() {} }
  })
  const run = runGrabEngine(baseOptions(transport, {
    runCount: 4,
    intervalMs: 50,
    targetSuccesses: 1,
    runLog: { clientId: ANON_CLIENT_ID }
  }))
  const summary = await run.promise
  await summary.runLogSaved
  const record = summary.runLogRecord

  assert.equal(record.shots.length, 4)
  assert.deepEqual(record.shots.map((shot) => shot.shot_index), [1, 2, 3, 4])
  assert.equal(record.summary.planned_shots, 4)
  assert.equal(record.summary.sent_shots, 1)
  assert.equal(record.summary.cancelled_shots, 3)
  assert.equal(record.summary.success_count, 1)
  assert.equal(record.summary.breaker_reason, TerminalReason.SuccessTargetReached)
  assert.equal(record.shots[0].outcome.kind, 'success')
  assert.equal(record.shots[0].circuit_breaker_tripped, true)
  for (let index = 1; index < 4; index += 1) {
    const shot = record.shots[index]
    assert.deepEqual(shot.outcome, { kind: 'cancelled_before_send' })
    // cancelled_before_send 未实际发射：计划时间保留，实际发射时间为 null
    assert.equal(typeof shot.planned_launch_unix_ms, 'number')
    assert.equal(shot.actual_launch_unix_ms, null)
    assert.equal(shot.circuit_breaker_tripped, false)
    assert.equal(shot.error, '排班已取消，未发送')
    assert.equal(shot.rtt_ms, null)
    assert.equal(shot.response_date, null)
    assert.equal(shot.business_code, null)
    assert.equal(shot.business_msg, null)
    assert.equal(shot.estimated_server_arrival_unix_ms, null)
  }
  assert.ok(record.events.some((event) => event.type === 'success'))
  const breakerEvent = record.events.find((event) => event.type === 'circuit_breaker')
  assert.ok(breakerEvent)
  assert.ok(breakerEvent.message.includes('熔断触发 success_target_reached'))

  // 单枪采集白名单：丢弃账号标识/raw_response，空值保持 null
  const session = createRunLogSession({
    runId: 'shot-null-run-001',
    config: { exchange_id: '10', run_count: 1, interval_ms: 100, wave_mode: 'standard' },
    sensitiveLiterals: ['13800138000', 'user-secret-001']
  })
  session.recordShot({
    accountId: 'account-secret-id',
    requestId: 'req-secret-id',
    rawResponse: '{"phone":"13800138000","login_name":"user-secret-001"}',
    shotIndex: 2,
    plannedLaunchUnixMs: 1000,
    actualLaunchUnixMs: 1002,
    estimatedServerArrivalUnixMs: null,
    rttMs: null,
    responseDate: '',
    businessCode: null,
    businessMsg: null,
    outcome: { kind: 'network_error' },
    circuitBreakerTripped: false,
    error: 'HTTP 401 ses_id=abc123456'
  })
  const record2 = session.finish({
    plannedShots: 2,
    sentShots: 1,
    cancelledShots: 1,
    successCount: 0,
    breakerReason: null,
    cancelledByCaller: false
  })
  const shot = record2.shots[0]
  assert.equal(shot.shot_index, 2)
  assert.equal(shot.estimated_server_arrival_unix_ms, null)
  assert.equal(shot.rtt_ms, null)
  assert.equal(shot.response_date, null)
  assert.equal(shot.business_code, null)
  assert.equal(shot.business_msg, null)
  assert.deepEqual(shot.outcome, { kind: 'network_error' })
  assert.ok(shot.error.includes('ses_id=[REDACTED]'))
  assert.equal('raw_response' in shot, false)
  assert.equal('account_id' in shot, false)
  assert.equal('request_id' in shot, false)
  assert.equal('accountId' in shot, false)
  const raw2 = JSON.stringify(record2)
  assert.equal(raw2.includes('raw_response'), false)
  assert.equal(raw2.includes('account-secret-id'), false)
  assert.equal(raw2.includes('req-secret-id'), false)
  assert.equal(raw2.includes('13800138000'), false)
})

test('主动停止与熔断都会自动保存运行日志', async () => {
  createMockUni()
  // 手动停止
  const cancelTransport = makeTransport(() => ({
    promise: Promise.resolve(exchangeMeta('系统繁忙', '1')),
    abort() {}
  })).transport
  const cancelRun = runGrabEngine(baseOptions(cancelTransport, {
    targetServerMs: Date.now() + 60000,
    runLog: { clientId: ANON_CLIENT_ID }
  }))
  cancelRun.cancel()
  const cancelSummary = await cancelRun.promise
  await cancelSummary.runLogSaved
  assert.equal(cancelSummary.cancelledByCaller, true)
  const cancelEnvelope = await loadRunLogEnvelope(cancelSummary.runLogRecord.run_id)
  assert.ok(cancelEnvelope)
  assert.equal(cancelEnvelope.upload, null)
  assert.equal(cancelEnvelope.record.summary.cancelled_by_caller, true)
  assert.ok(cancelEnvelope.record.events.some((event) => event.message.includes('用户主动停止任务')))

  // 熔断（已抢完）
  const breakerTransport = makeTransport(() => ({
    promise: Promise.resolve(exchangeMeta('已抢完', '2')),
    abort() {}
  })).transport
  const breakerRun = runGrabEngine(baseOptions(breakerTransport, {
    runCount: 3,
    intervalMs: 50,
    runLog: { clientId: ANON_CLIENT_ID }
  }))
  const breakerSummary = await breakerRun.promise
  await breakerSummary.runLogSaved
  assert.equal(breakerSummary.breakerReason, TerminalReason.SoldOut)
  const breakerEnvelope = await loadRunLogEnvelope(breakerSummary.runLogRecord.run_id)
  assert.ok(breakerEnvelope)
  assert.equal(breakerEnvelope.record.summary.breaker_reason, 'sold_out')
  assert.equal(breakerEnvelope.record.summary.success_count, 0)
  assert.equal(breakerEnvelope.record.shots[0].circuit_breaker_tripped, true)
  assert.ok(breakerEnvelope.record.events.some((event) => event.type === 'circuit_breaker'))
  const breakerRaw = JSON.stringify(breakerEnvelope.record)
  assert.equal(breakerRaw.includes('13800138000'), false)
  assert.equal(breakerRaw.includes('ses-secret-abcdef'), false)
})

test('缺失校时/预热值用 null 而非假 0', () => {
  const empty = clockFromInfo(null)
  assert.deepEqual(empty, {
    source: null,
    offset_ms: null,
    min_rtt_ms: null,
    confidence_ms: null,
    probe_success_count: null
  })
  const fallback = clockFromInfo({
    source: 'local_fallback',
    offsetMs: 0,
    minRttMs: 0,
    confidenceMs: Infinity,
    probeSuccessCount: 0
  })
  assert.deepEqual(fallback, {
    source: 'local_fallback',
    offset_ms: null,
    min_rtt_ms: null,
    confidence_ms: null,
    probe_success_count: 0
  })
  const session = createRunLogSession({
    runId: 'null-values-run-001',
    config: { exchange_id: '10', run_count: 1, interval_ms: 100, wave_mode: 'standard' }
  })
  const record = session.finish({ plannedShots: 1, sentShots: 0, cancelledShots: 1, successCount: 0 })
  assert.deepEqual(record.clock, {
    source: null,
    offset_ms: null,
    min_rtt_ms: null,
    confidence_ms: null,
    probe_success_count: null
  })
  assert.deepEqual(record.connection, { prewarm_success: null, prewarm_error: null })
  assert.equal(record.target_server_time, null)
  assert.equal(record.target_server_time_unix_ms, null)
  assert.equal(record.client_id, null)
})

// ==================== 本地持久化 ====================

test('本地存储回退：无文件接口时使用 uni.setStorage 保存并恢复最近记录', async () => {
  const env = createMockUni({ fs: false })
  const record = makeRecord('storage-run-001')
  await saveRunLogRecord(record)
  const stored = env.storage.get('auto_ticket_run_logs')
  assert.ok(stored && stored['storage-run-001'])
  assert.equal(stored['storage-run-001'].record.run_id, 'storage-run-001')
  const loaded = await loadRunLogEnvelope('storage-run-001')
  assert.equal(loaded.record.run_id, 'storage-run-001')
  const latest = await latestRunLogSummary()
  assert.equal(latest.run_id, 'storage-run-001')
  assert.equal(latest.uploaded, false)
})

test('重启后恢复最近记录（按结束时间倒序，含上传状态）', async () => {
  createMockUni()
  const older = makeRecord('run-older', { successCount: 0, breakerReason: null })
  older.started_at_unix_ms = 1000
  older.finished_at_unix_ms = 1500
  const newer = makeRecord('run-newer', { successCount: 1 })
  newer.started_at_unix_ms = 2000
  newer.finished_at_unix_ms = 2500
  await saveRunLogRecord(older)
  await saveRunLogRecord(newer)

  // 上传 new 后模拟重启：仅从本地存储重新扫描
  const uploadResult = await uploadSavedRunLog('run-newer')
  assert.equal(uploadResult.upload_id, 'ul-test-001')
  const list = await listRecentRunLogs()
  assert.equal(list.length, 2)
  assert.equal(list[0].run_id, 'run-newer')
  assert.equal(list[0].uploaded, true)
  assert.equal(list[0].upload_id, 'ul-test-001')
  assert.equal(list[0].uploaded_at, '2027-01-02T04:05:06.000Z')
  assert.equal(list[0].success_count, 1)
  assert.equal(list[0].shots_count, 1)
  assert.equal(list[0].events_count, 1)
  assert.equal(list[0].exchange_id, '10')
  assert.equal(list[0].run_count, 3)
  assert.equal(list[0].interval_ms, 100)
  assert.equal(list[0].wave_mode, 'standard')
  assert.equal(list[0].clock_source, 'json_milliseconds')
  assert.equal(list[1].run_id, 'run-older')
  assert.equal(list[1].uploaded, false)
  assert.equal(list[1].success_count, 0)
  const latest = await latestRunLogSummary()
  assert.equal(latest.run_id, 'run-newer')
})

test('最多保留最近 20 条，清理时跳过正在上传/写入中的记录', async () => {
  let pending = null
  const env = createMockUni({
    requestHandler: (options) => {
      pending = options
    }
  })
  const ids = []
  for (let index = 0; index < 20; index += 1) {
    const runId = `run-${String(index).padStart(4, '0')}`
    const record = makeRecord(runId)
    record.started_at_unix_ms = 1000 * (index + 1)
    record.finished_at_unix_ms = 1000 * (index + 1) + 100
    await saveRunLogRecord(record)
    ids.push(runId)
  }
  assert.equal(env.files.size, 20)

  // 最旧记录正在上传（持锁）
  const uploadPromise = uploadSavedRunLog('run-0000', { retryDelaysMs: [0, 0, 0] })
  assert.ok(await waitFor(() => pending !== null), 'upload request should be in flight')
  assert.ok(!uploadPromiseSettled(uploadPromise))

  for (let index = 20; index < 24; index += 1) {
    const runId = `run-${String(index).padStart(4, '0')}`
    const record = makeRecord(runId)
    record.started_at_unix_ms = 1000 * (index + 1)
    record.finished_at_unix_ms = 1000 * (index + 1) + 100
    await saveRunLogRecord(record)
    ids.push(runId)
  }
  // 24 条中保留最新 20 条，最旧的 4 条里 run-0000 被锁跳过，删除 run-0001/0002/0003
  assert.equal(env.files.size, 21)
  assert.ok(env.files.has('/mock_user_data/run_logs/run-0000.json'))
  for (const removedId of ['run-0001', 'run-0002', 'run-0003']) {
    assert.equal(env.files.has(`/mock_user_data/run_logs/${removedId}.json`), false)
  }
  assert.ok(env.files.has('/mock_user_data/run_logs/run-0023.json'))

  pending.success({
    statusCode: 200,
    data: {
      code: 0,
      message: 'success',
      data: {
        upload_id: 'ul-locked-old',
        run_id: 'run-0000',
        uploaded_at: '2027-01-02T04:05:06.000Z'
      }
    }
  })
  const uploadResult = await uploadPromise
  assert.equal(uploadResult.upload_id, 'ul-locked-old')

  const removed = await cleanupOldRunLogs(20)
  assert.equal(removed, 1)
  assert.equal(env.files.has('/mock_user_data/run_logs/run-0000.json'), false)
  assert.equal(env.files.size, 20)
  const recent = await listRecentRunLogs(50)
  assert.equal(recent.length, 20)
  assert.equal(recent[0].run_id, 'run-0023')
  assert.equal(ids.length, 24)
})

function uploadPromiseSettled(promise) {
  let settled = false
  promise.then(() => { settled = true }, () => { settled = true })
  return settled
}

// ==================== 脱敏 ====================

test('脱敏过滤手机号/login_name/user_id/ses_id/token/raw_response 并全程生效', async () => {
  const env = createMockUni()
  const session = createRunLogSession({
    runId: 'sanitize-run-001',
    config: { exchange_id: '10', run_count: 1, interval_ms: 100, wave_mode: 'standard' },
    clientId: 'anon-device-sanitize',
    sensitiveLiterals: ['13800138000', 'zhangsan_login', 'uid_987654', 'ses_abcdef123456']
  })
  session.recordShot({
    accountId: 'account-secret-id',
    requestId: 'req-secret-id',
    rawResponse: '{"phone":"13800138000","login_name":"zhangsan_login"}',
    shotIndex: 1,
    plannedLaunchUnixMs: 100,
    actualLaunchUnixMs: 102,
    estimatedServerArrivalUnixMs: 130,
    rttMs: 45.5,
    responseDate: 'Sat, 02 Jan 2027 04:00:00 GMT',
    businessCode: '1',
    businessMsg: '用户手机号 13800138000 登录名 zhangsan_login 失败',
    outcome: { kind: 'retryable' },
    circuitBreakerTripped: false,
    error: 'phone=13912345678 login_name:zhangsan_login user_id=uid_987654 ses_id=ses_abcdef123456 password=hunter2 token=abc.def.ghi'
  })
  const longMessage = `token=leak_value ${'x'.repeat(1200)}`
  session.recordEvent('info', 'shot', longMessage)
  session.recordEvent('info', 'shot', '抢到票了！request_id=req-secret-id shot_index=1')
  session.recordEvent(
    'warn',
    'engine',
    '{"login_name":"zhangsan_login","password":"hunter2","real_name":"张三"}'
  )
  const record = session.finish({
    plannedShots: 1,
    sentShots: 1,
    cancelledShots: 0,
    successCount: 0,
    breakerReason: null,
    cancelledByCaller: false,
    prewarmSuccess: false,
    prewarmError: 'connect failed phone 13800138000',
    clock: null
  })
  const raw = JSON.stringify(record)
  for (const secret of [
    '13800138000',
    '13912345678',
    'zhangsan_login',
    'uid_987654',
    'ses_abcdef123456',
    'hunter2',
    'abc.def.ghi',
    'leak_value',
    '张三',
    'account-secret-id',
    'req-secret-id',
    'raw_response'
  ]) {
    assert.equal(raw.includes(secret), false, `secret leaked: ${secret}`)
  }
  assert.ok(raw.includes('[REDACTED_PHONE]'))
  assert.ok(record.shots[0].error.includes('phone=[REDACTED]'))
  assert.ok(record.shots[0].error.includes('ses_id=[REDACTED]'))
  assert.ok(record.events[0].message.length <= 501)
  assert.ok(record.connection.prewarm_error.includes('REDACTED'))
  assert.equal(record.shots[0].business_code, '1')

  // 兜底脱敏：任意 JSON 中的敏感键被替换
  const cleaned = sanitizeRecordValue(
    { raw_response: 'secret raw', nested: { ses_id: 'x', ok: 1 } },
    []
  )
  assert.equal(cleaned.raw_response, '[REDACTED]')
  assert.equal(cleaned.nested.ses_id, '[REDACTED]')
  assert.equal(cleaned.nested.ok, 1)

  // 保存到本地与上传前同样脱敏
  const dirty = makeRecord('dirty-run-001')
  dirty.events = [{
    timestamp: new Date().toISOString(),
    timestamp_unix_ms: Date.now(),
    level: 'info',
    type: 'engine',
    message: 'phone=13912345678 token=abc.def.ghi raw_response=secret-auth'
  }]
  dirty.raw_response = 'secret raw response'
  await saveRunLogRecord(dirty)
  const savedRaw = env.files.get('/mock_user_data/run_logs/dirty-run-001.json')
  for (const secret of ['13912345678', 'abc.def.ghi', 'secret-auth', 'secret raw response']) {
    assert.equal(savedRaw.includes(secret), false, `saved secret leaked: ${secret}`)
  }
  assert.ok(savedRaw.includes('raw_response'))
  const result = await uploadSavedRunLog('dirty-run-001')
  assert.equal(result.upload_id, 'ul-test-001')
  const sentRaw = JSON.stringify(env.requests[0].data)
  for (const secret of ['13912345678', 'abc.def.ghi', 'secret-auth', 'secret raw response']) {
    assert.equal(sentRaw.includes(secret), false, `uploaded secret leaked: ${secret}`)
  }
  assert.equal(env.requests[0].data.client_id, ANON_CLIENT_ID)
})

// ==================== 上传 ====================

test('上传失败保留本地记录，仅对临时错误最多重试 3 次', async () => {
  const env = createMockUni({
    requestHandler: (options) => {
      options.success({ statusCode: 500, data: { code: 500, message: 'server error' } })
    }
  })
  const record = makeRecord('fail-run-001')
  await saveRunLogRecord(record)
  const path = '/mock_user_data/run_logs/fail-run-001.json'
  const before = env.files.get(path)

  await assert.rejects(
    () => uploadSavedRunLog('fail-run-001', { retryDelaysMs: [0, 0, 0] }),
    (error) => {
      assert.ok(error instanceof RunLogUploadError)
      assert.equal(error.kind, 'server')
      assert.equal(error.retryable, true)
      assert.ok(error.message.includes('服务器错误'))
      assert.equal(error.http_status, 500)
      return true
    }
  )
  assert.equal(env.requests.length, 4, '1 initial + 3 retries')
  assert.equal(env.files.get(path), before)
  const envelope = await loadRunLogEnvelope('fail-run-001')
  assert.equal(envelope.upload, null)
  assert.equal(envelope.record.run_id, 'fail-run-001')

  // 不上报重试：HTTP 400 业务错误只请求 1 次
  const env400 = createMockUni({
    requestHandler: (options) => {
      options.success({ statusCode: 400, data: { code: 400, message: 'invalid run_id' } })
    }
  })
  await saveRunLogRecord(makeRecord('biz-fail-run-001'))
  await assert.rejects(
    () => uploadSavedRunLog('biz-fail-run-001', { retryDelaysMs: [0, 0, 0] }),
    (error) => {
      assert.equal(error.kind, 'business')
      assert.equal(error.retryable, false)
      assert.ok(error.message.includes('请求被服务端拒绝'))
      assert.ok(error.message.includes('invalid run_id'))
      return true
    }
  )
  assert.equal(env400.requests.length, 1)
})

test('上传错误分类：网络/超时/服务器/业务错误', async () => {
  async function classify(handler) {
    const env = createMockUni({ requestHandler: handler })
    await saveRunLogRecord(makeRecord('classify-run-001'))
    try {
      await uploadSavedRunLog('classify-run-001', { retryDelaysMs: [0, 0, 0] })
      return { env, error: null }
    } catch (error) {
      return { env, error }
    }
  }

  const network = await classify((options) => options.fail({ errMsg: 'request:fail network down' }))
  assert.equal(network.error.kind, 'network')
  assert.equal(network.error.retryable, true)
  assert.ok(network.error.message.includes('网络错误'))
  assert.equal(network.env.requests.length, 4)

  const timeout = await classify((options) => options.fail({ errMsg: 'request:fail timeout' }))
  assert.equal(timeout.error.kind, 'timeout')
  assert.equal(timeout.error.retryable, true)
  assert.ok(timeout.error.message.includes('上传超时'))
  assert.equal(timeout.env.requests.length, 4)

  const server429 = await classify((options) => {
    options.success({ statusCode: 429, data: { code: 429, message: 'rate limited' } })
  })
  assert.equal(server429.error.kind, 'server')
  assert.equal(server429.error.retryable, true)
  assert.equal(server429.error.http_status, 429)
  assert.equal(server429.env.requests.length, 4)

  const business = await classify((options) => {
    options.success({ statusCode: 200, data: { code: 1234, message: 'bad payload' } })
  })
  assert.equal(business.error.kind, 'business')
  assert.equal(business.error.retryable, false)
  assert.equal(business.error.business_code, 1234)
  assert.ok(business.error.message.includes('业务错误'))
  assert.equal(business.env.requests.length, 1)

  // 临时错误后恢复：第 3 次请求成功
  let attempts = 0
  const recovered = await classify((options) => {
    attempts += 1
    if (attempts < 3) {
      options.fail({ errMsg: 'request:fail network down' })
      return
    }
    successUploadHandler(options)
  })
  assert.equal(recovered.error, null)
  assert.equal(recovered.env.requests.length, 3)
})

test('统计地址为空给出明确提示且不修改本地记录', async () => {
  createMockUni({
    config: { statsApiBase: '   ', clientId: ANON_CLIENT_ID },
    requestHandler: successUploadHandler
  })
  const record = makeRecord('empty-base-run-001')
  await saveRunLogRecord(record)
  await assert.rejects(
    () => uploadRunLog(record),
    (error) => {
      assert.ok(error instanceof RunLogUploadError)
      assert.equal(error.kind, 'config')
      assert.equal(error.retryable, false)
      assert.ok(error.message.includes('未配置统计服务地址'))
      return true
    }
  )
  await assert.rejects(
    () => uploadSavedRunLog('empty-base-run-001'),
    (error) => {
      assert.equal(error.kind, 'config')
      assert.ok(error.message.includes('未配置统计服务地址'))
      return true
    }
  )
  const envelope = await loadRunLogEnvelope('empty-base-run-001')
  assert.equal(envelope.upload, null)
})

test('上传成功记录 upload_id/uploaded_at 且同一 run_id 幂等', async () => {
  const env = createMockUni()
  const record = makeRecord('ok-run-001')
  await saveRunLogRecord(record)
  const result = await uploadSavedRunLog('ok-run-001')
  assert.equal(result.run_id, 'ok-run-001')
  assert.equal(result.upload_id, 'ul-test-001')
  assert.equal(result.uploaded_at, '2027-01-02T04:05:06.000Z')
  assert.equal(result.already_uploaded, false)
  assert.equal(env.requests.length, 1)

  const sent = env.requests[0].data
  assert.equal(sent.run_id, 'ok-run-001')
  assert.equal(sent.client_id, ANON_CLIENT_ID)
  assert.equal(sent.upload, undefined)
  assert.equal(sent.schema_version, 1)
  assert.equal(sent.platform, 'miniapp')
  // 不包含账号标识/敏感信息
  const sentRaw = JSON.stringify(sent)
  for (const secret of ['13800138000', 'user-secret-001', 'ses-secret-abcdef', 'account-secret-id']) {
    assert.equal(sentRaw.includes(secret), false)
  }

  const envelope = await loadRunLogEnvelope('ok-run-001')
  assert.equal(envelope.upload.upload_id, 'ul-test-001')
  assert.equal(envelope.upload.uploaded_at, '2027-01-02T04:05:06.000Z')

  const again = await uploadSavedRunLog('ok-run-001')
  assert.equal(again.already_uploaded, true)
  assert.equal(again.upload_id, 'ul-test-001')
  assert.equal(env.requests.length, 1, 'second upload should not send another request')
})

test('重复点击阻止：上传进行中再次调用返回 busy 且不重复发请求', async () => {
  let pending = null
  const env = createMockUni({
    requestHandler: (options) => {
      pending = options
    }
  })
  await saveRunLogRecord(makeRecord('busy-run-001'))
  const first = uploadSavedRunLog('busy-run-001')
  assert.ok(await waitFor(() => pending !== null))
  assert.equal(env.requests.length, 1)

  await assert.rejects(
    () => uploadSavedRunLog('busy-run-001'),
    (error) => {
      assert.ok(error instanceof RunLogOperationError)
      assert.equal(error.code, 'busy')
      assert.ok(error.message.includes('正在上传'))
      return true
    }
  )
  assert.equal(env.requests.length, 1)

  pending.success({
    statusCode: 200,
    data: {
      code: 0,
      message: 'success',
      data: {
        upload_id: 'ul-busy-001',
        run_id: 'busy-run-001',
        uploaded_at: '2027-01-02T04:05:06.000Z'
      }
    }
  })
  const result = await first
  assert.equal(result.upload_id, 'ul-busy-001')
})

test('上传不干扰抢券：慢上传进行中，抢券任务仍按计划完成并自动落盘', async () => {
  let pending = null
  const env = createMockUni({
    requestHandler: (options) => {
      pending = options
    }
  })
  await saveRunLogRecord(makeRecord('upload-bg-run-001'))
  const uploadPromise = uploadSavedRunLog('upload-bg-run-001', { retryDelaysMs: [0, 0, 0] })
  assert.ok(await waitFor(() => pending !== null), 'upload should be in flight')

  const { transport } = makeTransport(() => ({
    promise: Promise.resolve(exchangeMeta('系统繁忙', '1')),
    abort() {}
  }))
  const startedAt = Date.now()
  const run = runGrabEngine(baseOptions(transport, {
    runCount: 2,
    intervalMs: 50,
    targetServerMs: Date.now() + 150,
    runLog: { clientId: ANON_CLIENT_ID }
  }))
  const summary = await run.promise
  await summary.runLogSaved
  const elapsed = Date.now() - startedAt

  assert.ok(summary.runLogRecord)
  assert.ok(elapsed < 1500, `engine should not be blocked by upload, elapsed=${elapsed}`)
  const engineEnvelope = await loadRunLogEnvelope(summary.runLogRecord.run_id)
  assert.ok(engineEnvelope)
  assert.equal(pending !== null, true)
  assert.equal(env.requests.length, 1, 'slow upload still waiting, not finished')

  pending.success({
    statusCode: 200,
    data: {
      code: 0,
      message: 'success',
      data: {
        upload_id: 'ul-bg-001',
        run_id: 'upload-bg-run-001',
        uploaded_at: '2027-01-02T04:05:06.000Z'
      }
    }
  })
  const uploadResult = await uploadPromise
  assert.equal(uploadResult.upload_id, 'ul-bg-001')
})

test('上传按钮状态机：空/可上传/上传中/已上传/失败重试', () => {
  const empty = getRunLogUploadButtonState({ latest: null })
  assert.equal(empty.state, 'empty')
  assert.equal(empty.disabled, true)
  assert.equal(empty.text, '上传本次日志')

  const ready = getRunLogUploadButtonState({ latest: { uploaded: false } })
  assert.equal(ready.state, 'ready')
  assert.equal(ready.disabled, false)
  assert.equal(ready.text, '上传本次日志')

  const uploading = getRunLogUploadButtonState({
    latest: { uploaded: false },
    uploading: true
  })
  assert.equal(uploading.state, 'uploading')
  assert.equal(uploading.disabled, true)
  assert.equal(uploading.text, '正在上传...')

  const uploaded = getRunLogUploadButtonState({
    latest: { uploaded: true, upload_id: 'ul-1' }
  })
  assert.equal(uploaded.state, 'uploaded')
  assert.equal(uploaded.disabled, true)
  assert.equal(uploaded.text, '已上传')

  const failed = getRunLogUploadButtonState({
    latest: { uploaded: false },
    failed: true,
    error: '网络错误'
  })
  assert.equal(failed.state, 'failed')
  assert.equal(failed.disabled, false)
  assert.equal(failed.text, '上传失败，重试')
})

test('目标时间格式带本地时区偏移', () => {
  const iso = formatTargetServerTime(1798862400000)
  assert.match(iso, /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}[+-]\d{2}:\d{2}$/)
  assert.equal(new Date(iso).getTime(), 1798862400000)
})

test('cancelled_before_send 的 shot 不记录实际发射时间，保留计划时间与其他字段', () => {
  const session = createRunLogSession({
    runId: 'cancelled-shot-run-001',
    config: { exchange_id: '10', run_count: 2, interval_ms: 100, wave_mode: 'standard' }
  })
  session.recordShot({
    shotIndex: 2,
    plannedLaunchUnixMs: 1798862400100,
    actualLaunchUnixMs: 1798862400199,
    estimatedServerArrivalUnixMs: null,
    rttMs: null,
    outcome: { kind: 'cancelled_before_send' },
    error: '熔断后取消，未发送'
  })
  session.recordShot({
    shotIndex: 1,
    plannedLaunchUnixMs: 1798862400000,
    actualLaunchUnixMs: 1798862400002,
    outcome: { kind: 'success' }
  })
  const record = session.finish({
    plannedShots: 2,
    sentShots: 1,
    cancelledShots: 1,
    successCount: 1,
    breakerReason: 'success_target_reached',
    cancelledByCaller: false
  })
  assert.equal(record.shots.length, 2)
  assert.equal(record.shots[0].shot_index, 1)
  assert.equal(record.shots[0].actual_launch_unix_ms, 1798862400002)
  const cancelled = record.shots[1]
  assert.equal(cancelled.shot_index, 2)
  assert.equal(cancelled.planned_launch_unix_ms, 1798862400100)
  assert.equal(cancelled.actual_launch_unix_ms, null)
  assert.equal(cancelled.estimated_server_arrival_unix_ms, null)
  assert.deepEqual(cancelled.outcome, { kind: 'cancelled_before_send' })
  assert.equal(cancelled.error, '熔断后取消，未发送')
})
