import { BASE_URL, REQUEST_HEADERS } from './constants.js'

// 不允许手动设置的请求头（uni-app 运行环境自动管理这些字段）
const UNSAFE_HEADERS = new Set(['user-agent', 'host', 'connection', 'content-length'])

// 过滤掉会被 uni-app 运行时自动覆盖的请求头
function sanitizeHeaders(headers = {}) {
  const safe = {}
  Object.keys(headers).forEach((key) => {
    if (!UNSAFE_HEADERS.has(key.toLowerCase())) {
      safe[key] = headers[key]
    }
  })
  return safe
}

/**
 * 发起可中止 JSON 请求，并保留 HTTP 状态码、响应头与起止时间。
 * 非 2xx 也会 resolve（供抢券引擎识别 401/403/429），只有网络错误才 reject。
 * @returns {{promise: Promise<Object>, abort: Function}}
 */
export function requestJson(path, data, options = {}) {
  const timeout = Number(options.timeout) > 0 ? Number(options.timeout) : 8000
  let task = null
  let settled = false

  const promise = new Promise((resolve, reject) => {
    const startedAt = Date.now()
    task = uni.request({
      url: `${BASE_URL}${path}`,
      method: 'POST',
      timeout,
      header: sanitizeHeaders(REQUEST_HEADERS),
      data: typeof data === 'string' ? data : JSON.stringify(data),
      success: (res) => {
        if (settled) return
        settled = true
        resolve({
          statusCode: Number(res.statusCode) || 0,
          header: res.header || {},
          data: res.data,
          startedAt,
          finishedAt: Date.now()
        })
      },
      fail: (err) => {
        if (settled) return
        settled = true
        const error = new Error((err && err.errMsg) || '网络请求失败')
        error.aborted = /abort/i.test(String((err && err.errMsg) || ''))
        reject(error)
      }
    })
  })

  return {
    promise,
    abort() {
      try {
        if (task && typeof task.abort === 'function') task.abort()
      } catch {
        // 请求已完成时 abort 可能抛错，忽略即可
      }
    }
  }
}

export function getResponseDateHeader(header) {
  if (!header || typeof header !== 'object') return ''
  return header.Date || header.date || header['Date'] || header['date'] || ''
}

// 发起请求并解析响应头中的 Date 字段，返回服务器时间戳（毫秒）
export function fetchServerTime(path, data) {
  const request = requestJson(path, data, { timeout: 8000 })
  return request.promise.then((res) => {
    if (res.statusCode < 200 || res.statusCode >= 300) {
      throw new Error(`请求失败，状态码: ${res.statusCode}`)
    }
    const dateHeader = getResponseDateHeader(res.header)
    if (!dateHeader) {
      throw new Error('响应头缺少 Date 字段')
    }
    const serverTime = new Date(dateHeader).getTime()
    if (Number.isNaN(serverTime)) {
      throw new Error('服务器时间格式无效')
    }
    return serverTime
  })
}

// uni.request Promise 包装，统一错误处理
export function postJson(path, data) {
  const request = requestJson(path, data)
  return request.promise.then((res) => {
    if (res.statusCode >= 200 && res.statusCode < 300) {
      return res.data
    }
    throw new Error(`请求失败，状态码: ${res.statusCode}`)
  })
}
