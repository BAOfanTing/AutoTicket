<template>
  <view class="page">
    <!-- 顶部横幅图片 -->
    <view class="hero">
      <image class="hero-image" src="../../resouse/home.jpg" mode="widthFix" />
    </view>

    <!-- 免责声明 -->
    <view class="disclaimer">仅供学习使用</view>

    <!-- 登录账号槽位：3 个圆形头像横排，与 Python 版一致 -->
    <view class="card accounts-card">
      <view class="card-head">
        <text class="title">登录</text>
      </view>

      <view class="accounts-row">
        <view
          v-for="(slot, idx) in accountSlots"
          :key="idx"
          class="account-slot"
          :class="{ active: idx === activeProfileIndex && slot.profile }"
          @click="onSlotClick(idx)"
        >
          <!-- 圆形头像区 -->
          <view class="avatar-wrap">
            <!-- 已登录：蓝色实心圆 + 首字 -->
            <view
              v-if="slot.profile && slot.loggedIn"
              class="avatar avatar-filled"
              @click.stop="switchProfile(idx)"
            >
              <text class="avatar-text">{{ avatarChar(slot.profile) }}</text>
              <view class="badge-dot"></view>
            </view>
            <!-- 未登录 / 空槽：灰色虚线圆 + 加号 -->
            <view v-else class="avatar avatar-empty" @click.stop="onSlotClick(idx)">
              <text class="avatar-plus">+</text>
            </view>
            <!-- 悬停/点击出现的红叉：仅已登录账号 -->
            <view
              v-if="slot.profile && slot.loggedIn"
              class="close-x"
              @click.stop="onSlotClose(idx)"
            >
              <text class="close-x-text">×</text>
            </view>
          </view>

          <!-- 右侧信息（4 行：名称 / 积分 / 每日任务 / 运行状态，避免积分被截断） -->
          <view class="slot-info">
            <template v-if="slot.profile && slot.loggedIn">
              <!-- 第 1 行：名称 -->
              <text class="slot-line slot-name">{{ displayName(slot.profile) }}</text>
              <!-- 第 2 行：积分（单独一行，保证一定可见） -->
              <text class="slot-line slot-integral">积分 {{ slot.integral }}</text>
              <!-- 第 3 行：每日任务状态 -->
              <text class="slot-line slot-task">{{ slot.dailyTaskDone ? '✅ 每日' : '☐ 每日' }}</text>
              <!-- 第 4 行：运行状态 -->
              <text
                class="slot-line slot-run"
                :style="{ color: slot.running ? '#67C23A' : '#E6A23C' }"
              >● {{ slot.running ? '运行中' : '未运行' }}</text>
            </template>
            <template v-else>
              <text class="slot-line slot-name-empty">{{ slot.profile ? slot.profile.name : '点击登录' }}</text>
              <text class="slot-line slot-integral slot-integral-empty">积分 —</text>
              <text class="slot-line slot-task">未登录</text>
              <text class="slot-line slot-run" style="color:#E6A23C;">● 未运行</text>
            </template>
          </view>
        </view>
      </view>
    </view>

    <!-- 配置参数卡片 -->
    <view class="card">
      <view class="card-head">
        <text class="title">配置参数</text>
      </view>

      <!-- 兑换面额选择 -->
      <view class="field">
        <text class="label">优惠券面额</text>
        <picker mode="selector" :range="exchangeOptions" range-key="label" :value="exchangeIndex" @change="onExchangeChange">
          <view class="input picker">
            <text class="input-value">{{ exchangeOptions[exchangeIndex].label }}</text>
            <text class="picker-arrow">▾</text>
          </view>
        </picker>
      </view>

      <!-- 定时抢票时间设置 -->
      <view class="field">
        <text class="label">抢票时间</text>
        <input v-model="form.runTime" class="input" placeholder="YYYY-MM-DD HH:MM:SS" placeholder-style="color:#5f6368;" />
      </view>

      <!-- 波次模式 -->
      <view class="field">
        <text class="label">波次模式</text>
        <picker mode="selector" :range="waveModeOptions" range-key="label" :value="waveModeIndex" @change="onWaveModeChange">
          <view class="input picker">
            <text class="input-value">{{ waveModeOptions[waveModeIndex].label }}</text>
            <text class="picker-arrow">▾</text>
          </view>
        </picker>
        <text class="wave-mode-hint">{{ waveModeHint }}</text>
      </view>

      <!-- 运行次数与间隔（并列布局） -->
      <view class="field inline">
        <view class="half">
          <text class="label">运行次数</text>
          <input v-model="form.runCount" class="input" placeholder="1~50 次" placeholder-style="color:#5f6368;" />
        </view>
        <view class="half">
          <text class="label">运行间隔(秒)</text>
          <input
            v-model="form.timeSleep"
            class="input"
            :disabled="form.waveMode !== 'standard'"
            :class="{ 'input-disabled': form.waveMode !== 'standard' }"
            placeholder=">= 0.05 秒"
            placeholder-style="color:#5f6368;"
          />
        </view>
      </view>

      <!-- 操作按钮组 -->
      <view class="actions">
        <view class="action-row">
          <button class="btn btn-primary flex-1" @click="startProgram" :disabled="running || !isLoggedIn">启动</button>
          <button class="btn btn-fill-error flex-1" @click="stopProgram" :disabled="!running">停止</button>
        </view>
        <view class="action-row">
          <button class="btn btn-outline flex-1" @click="runDailyTask" :disabled="running || dailyTaskRunning || !isLoggedIn">
            {{ dailyTaskRunning ? '执行中...' : '执行每日任务' }}
          </button>
          <button class="btn btn-success flex-1" @click="goQrCode" :disabled="!isLoggedIn">绿色出行码</button>
        </view>
      </view>
    </view>

    <!-- 实时统计卡片（服务端 stats_enabled=false 时隐藏） -->
    <view class="card" v-if="statsVisible">
      <view class="card-head">
        <text class="title">实时统计</text>
      </view>
      <view class="stats-grid">
        <view class="stat-card">
          <text class="stat-label">在线人数</text>
          <text class="stat-value" style="color:#1e8e3e;">{{ statsOnline }}</text>
        </view>
        <view class="stat-card">
          <text class="stat-label">今日访问</text>
          <text class="stat-value">{{ statsVisits }}</text>
        </view>
        <view class="stat-card">
          <text class="stat-label">2元券</text>
          <text class="stat-value">{{ statsType9 }}</text>
        </view>
        <view class="stat-card">
          <text class="stat-label">4元券</text>
          <text class="stat-value">{{ statsType10 }}</text>
        </view>
        <view class="stat-card">
          <text class="stat-label">6元券</text>
          <text class="stat-value">{{ statsType11 }}</text>
        </view>
      </view>
    </view>

    <view class="card">
      <view class="card-head">
        <text class="title">运行日志</text>
        <view class="log-head-actions">
          <!-- 上传本次日志：无记录禁用 / 有未上传可点 / 正在上传... / 已上传 / 上传失败，可重试 -->
          <button
            class="run-log-upload-btn"
            :class="{ 'run-log-upload-btn-disabled': runLogButtonState.disabled }"
            :disabled="runLogButtonState.disabled"
            @click="openRunLogUploadModal"
          >{{ runLogButtonState.text }}</button>
          <!-- 日志范围切换：全部账号 / 仅当前账号 -->
          <view class="log-filter" @click="showAllLogs = !showAllLogs">
            <text class="log-filter-text">{{ showAllLogs ? '全部账号' : '仅当前' }}</text>
          </view>
        </view>
      </view>
      <view
        v-if="runLogStatusLine"
        class="run-log-status-line"
        :class="`run-log-status-${runLogStatusLine.kind}`"
      >{{ runLogStatusLine.text }}</view>
      <scroll-view scroll-y class="log-box">
        <view
          class="log-line"
          :class="{ 'log-line-bold': typeof item === 'object' && item.bold }"
          v-for="(item, idx) in visibleLogs"
          :key="idx"
        >{{ typeof item === 'object' ? item.text : item }}</view>
        <view v-if="visibleLogs.length === 0" class="log-empty">暂无日志</view>
      </scroll-view>
    </view>

    <!-- 运行日志上传确认弹窗：先展示摘要与上传内容/隐私说明，用户确认后才上传 -->
    <view v-if="runLogModalVisible" class="modal-mask" @click.self="closeRunLogUploadModal">
      <view class="modal-card">
        <text class="modal-title">上传运行日志</text>
        <text class="modal-subtitle">请确认本次记录摘要与上传内容说明，确认后才会发送到统计服务</text>
        <scroll-view scroll-y class="modal-summary">
          <view
            class="run-log-summary-row"
            v-for="row in runLogSummaryRows"
            :key="row.label"
          >
            <text class="run-log-summary-label">{{ row.label }}</text>
            <text class="run-log-summary-value">{{ row.value }}</text>
          </view>
        </scroll-view>
        <view class="run-log-privacy">
          <text class="run-log-privacy-title">上传内容与隐私说明</text>
          <text class="run-log-privacy-text">仅上传本次抢券任务的结构化诊断数据：配置、真实校时结果、连接预热结果、运行摘要、每枪诊断（射次/时间/耗时/业务码/结果）与阶段事件日志。</text>
          <text class="run-log-privacy-text">不会上传手机号、真实姓名、login_name、user_id、ses_id、密码、短信验证码、token、完整认证报文、raw_response、RSA 私钥/签名/会话密钥或任何账号标识；仅附带匿名设备 client_id。事件与错误文本上传前会脱敏并限制长度。</text>
        </view>
        <view
          v-if="runLogModalStatus"
          class="run-log-upload-status"
          :class="`run-log-status-${runLogModalStatus.kind}`"
        >{{ runLogModalStatus.text }}</view>
        <view class="modal-actions">
          <button
            class="btn btn-outline flex-1"
            :disabled="runLogUploading"
            @click="closeRunLogUploadModal"
          >{{ runLogModalCancelText }}</button>
          <button
            class="btn btn-primary flex-1"
            :disabled="!canConfirmRunLogUpload"
            @click="confirmUploadRunLog"
          >{{ runLogModalConfirmText }}</button>
        </view>
      </view>
    </view>
  </view>
</template>

<script setup>
import { ref, reactive, computed, watch, nextTick } from 'vue'
import { onLoad, onUnload } from '@dcloudio/uni-app'
import { runDailyTaskWorkflow, isDailyTaskComplete, grabCrypto } from '../../src/services/taskService'
import { loadAuth, loadConfig, saveProfiles, loadProfiles, saveActiveProfileIndex, loadActiveProfileIndex } from '../../src/utils/storage'
import { formatDateTime, getNextRunTime, normalizeRunTime, validateRunTime } from '../../src/utils/time'
import { queryUserInfo } from '../../src/services/authService'
import { isStatsEnabled, fetchStats, reportOnline, reportOffline, reportGrab, getClientId } from '../../src/services/statsService'
import { runGrabEngine } from '../../src/services/grabEngine'
import {
  uploadSavedRunLog,
  latestRunLogSummary,
  getRunLogUploadButtonState
} from '../../src/services/runLog'

// ==================== 多开 Profile 管理 ====================
/** 最多账号数：与 Python 版 3 个圆形头像槽位一致 */
const MAX_PROFILES = 3
/** 每个账号独立的抢券运行句柄，用于精确停止与防止串台 */
const activeGrabRuns = new Map()

function grabRunKey(profile) {
  return profile?.id || profile?.auth?.loginName || profile?.name || 'anonymous'
}

/** Profile 列表 */
const profiles = ref([])
/** 当前选中的 Profile 索引 */
const activeProfileIndex = ref(0)

/** 当前选中的 Profile */
const currentProfile = computed(() => profiles.value[activeProfileIndex.value] || null)

/** 当前 Profile 的日志 */
const currentLogs = computed(() => currentProfile.value?.logs || [])

/** 是否显示全部账号的日志（默认全部，避免并发时只看得到当前账号） */
const showAllLogs = ref(true)

/**
 * 日志区实际展示的内容。
 *
 * 默认合并所有账号的日志——每条日志本身已带 `[时间] [账号名]` 前缀，
 * 合并后仍能一眼区分归属；两个账号同时跑任务时不会只剩当前账号的日志。
 */
const visibleLogs = computed(() => {
  if (!showAllLogs.value) {
    return currentLogs.value
  }
  const merged = []
  profiles.value.forEach((p) => {
    (p.logs || []).forEach((item) => merged.push(item))
  })
  // 按写入时间排序，保证并发时日志顺序正确
  merged.sort((a, b) => (a.ts || 0) - (b.ts || 0))
  return merged.length > 300 ? merged.slice(-300) : merged
})

/** 当前 Profile 是否已登录 */
const isLoggedIn = computed(() => Boolean(currentProfile.value?.auth?.loginName && currentProfile.value?.auth?.sesId))

/** 当前 Profile 是否正在运行任务 */
const running = computed(() => Boolean(currentProfile.value?.state?.running))
/** 当前 Profile 是否正在执行每日任务 */
const dailyTaskRunning = computed(() => Boolean(currentProfile.value?.state?.dailyTaskRunning))
/** 当前 Profile 每日任务是否已完成 */
const dailyTaskDone = computed(() => Boolean(currentProfile.value?.state?.dailyTaskDone))

/** 当前剩余积分 */
const remainIntegral = ref(0)

/**
 * 3 个账号槽位视图数据：固定渲染 3 个位置，
 * 每个槽位携带该账号的登录态、积分、运行态，互不影响。
 */
const accountSlots = computed(() => {
  const list = []
  for (let i = 0; i < MAX_PROFILES; i += 1) {
    const p = profiles.value[i] || null
    const loggedIn = Boolean(p && p.auth?.loginName && p.auth?.sesId && p.auth.isLoggedIn)
    list.push({
      profile: p,
      loggedIn,
      // 每个账号自己的积分，不再共用当前账号的 remainIntegral
      integral: Number(p?.auth?.remainIntegral || 0),
      // 每个账号自己的运行状态，与是否为当前选中账号无关
      running: Boolean(p?.state?.running),
      dailyTaskDone: Boolean(p?.state?.dailyTaskDone)
    })
  }
  return list
})

/** 取账号头像首字（优先真实姓名，其次账号名） */
function avatarChar(profile) {
  const name = profile?.auth?.displayName || profile?.name || '账'
  return String(name).slice(0, 1)
}

/** 取账号显示名（优先真实姓名，其次账号名） */
function displayName(profile) {
  return profile?.auth?.displayName || profile?.auth?.loginName || profile?.name || '未登录'
}

/** 取本地时区的今天日期（YYYY-MM-DD）
 *
 * 不能用 toISOString()：那是 UTC 日期，东八区早上 8 点前会算成前一天，
 * 导致每日任务的"今天已完成"判断跨日错乱。
 */
function localToday() {
  const d = new Date()
  const m = String(d.getMonth() + 1).padStart(2, '0')
  const day = String(d.getDate()).padStart(2, '0')
  return `${d.getFullYear()}-${m}-${day}`
}

/** 配置表单（绑定当前 Profile） */
const form = reactive({
  loginName: '',
  userId: '',
  sesId: '',
  exchangeId: '10',
  runTime: getNextRunTime(),
  runCount: '10',
  timeSleep: '0.1',
  waveMode: 'optimized'
})

/** 优惠券面额选项 */
const exchangeOptions = [
  { label: '2元优惠券', value: '9' },
  { label: '4元优惠券', value: '10' },
  { label: '6元优惠券', value: '11' }
]
/** 当前选中的优惠券面额索引 */
const exchangeIndex = ref(1)

/** 波次模式选项（默认优化） */
const waveModeOptions = [
  { label: '优化（自动排班）', value: 'optimized' },
  { label: '标准（等间隔）', value: 'standard' }
]
const waveModeIndex = ref(0)
const waveModeHint = computed(() => form.waveMode === 'standard'
  ? '标准模式：按运行间隔等间隔发射，最小 0.05 秒'
  : '优化模式自动排班：前 10 枪约 100ms 间隔，50ms 起发/下限；运行间隔不参与排班')

function normalizeWaveMode(value) {
  return value === 'standard' ? 'standard' : 'optimized'
}

// ==================== 实时统计（全局共享） ====================
const statsEnabled = isStatsEnabled()
const statsOnline = ref(0)
const statsVisits = ref(0)
const statsType9 = ref(0)
const statsType10 = ref(0)
const statsType11 = ref(0)
/**
 * 统计模块是否显示。
 *
 * 初始为 false：等第一次轮询拿到服务端数据后再决定是否显示，
 * 避免启动瞬间闪出一个全 0 的面板。
 * 与 statsEnabled（本地是否配置了服务端地址）是两个独立概念。
 */
const statsVisible = ref(false)
let statsTimer = null

// ==================== 账号槽位交互 ====================

/**
 * 点击槽位：
 * - 已登录 → 切换到该账号
 * - 未登录 → 跳转登录页，登录后写回该槽位
 * - 空槽位 → 新建账号并跳转登录页
 */
function onSlotClick(idx) {
  const p = profiles.value[idx]
  const loggedIn = Boolean(p && p.auth?.loginName && p.auth?.sesId && p.auth.isLoggedIn)

  if (loggedIn) {
    switchProfile(idx)
    return
  }

  // 未登录 / 空槽位：进入登录页登录该槽位
  goLoginForSlot(idx)
}

/** 跳转登录页并为指定槽位登录 */
function goLoginForSlot(idx) {
  // 确保槽位存在，不存在则先创建
  while (profiles.value.length <= idx && profiles.value.length < MAX_PROFILES) {
    createEmptyProfile()
  }
  if (!profiles.value[idx]) {
    uni.showToast({ title: `最多 ${MAX_PROFILES} 个账号`, icon: 'none' })
    return
  }
  // 记录目标槽位，登录页登录成功后写回这里
  saveActiveProfileIndex(idx)
  activeProfileIndex.value = idx
  uni.navigateTo({ url: `/pages/login/login?slot=${idx}` })
}

/** 创建一个空 Profile（不切换选中） */
function createEmptyProfile() {
  profiles.value.push({
    id: 'profile_' + Date.now() + '_' + profiles.value.length,
    name: `账号${profiles.value.length + 1}`,
    auth: {
      loginName: '',
      userId: '',
      sesId: '',
      isLoggedIn: false,
      displayName: '',
      remainIntegral: 0
    },
    config: {
      exchangeId: '10',
      runTime: getNextRunTime(),
      runCount: '10',
      timeSleep: '0.1',
      waveMode: 'optimized'
    },
    state: {
      running: false,
      stopRequested: false,
      dailyTaskRunning: false,
      dailyTaskDone: false,
      dailyTaskDoneDate: '',
      timerId: null
    },
    logs: []
  })
  return profiles.value[profiles.value.length - 1]
}

/**
 * 点击红色 ×：退出该账号登录。
 * 该账号有任务在跑时先阻止，避免任务中途掉凭证。
 */
function onSlotClose(idx) {
  const p = profiles.value[idx]
  if (!p) return

  if (p.state?.running || p.state?.dailyTaskRunning) {
    uni.showToast({ title: '请先停止该账号的任务', icon: 'none' })
    return
  }

  uni.showModal({
    title: '退出登录',
    content: `确定退出 ${displayName(p)} 吗？`,
    confirmText: '退出',
    confirmColor: '#F56C6C',
    success: (res) => {
      if (res.confirm) doLogoutSlot(idx)
    }
  })
}

/** 执行某个槽位的退出登录 */
function doLogoutSlot(idx) {
  const p = profiles.value[idx]
  if (!p) return

  p.auth.loginName = ''
  p.auth.userId = ''
  p.auth.sesId = ''
  p.auth.isLoggedIn = false
  p.auth.displayName = ''
  p.auth.remainIntegral = 0
  p.state.running = false
  p.state.dailyTaskRunning = false
  p.state.dailyTaskDone = false
  p.state.dailyTaskDoneDate = ''
  if (p.state.timerId) {
    clearTimeout(p.state.timerId)
    p.state.timerId = null
  }
  p.logs = []

  if (idx === activeProfileIndex.value) {
    remainIntegral.value = 0
  }

  saveProfiles(profiles.value)
  uni.showToast({ title: '已退出登录', icon: 'none' })
}

// ==================== Profile 操作 ====================

/** 创建新 Profile 并切换过去 */
function addProfile() {
  if (profiles.value.length >= MAX_PROFILES) {
    uni.showToast({ title: `最多 ${MAX_PROFILES} 个账号`, icon: 'none' })
    return
  }
  createEmptyProfile()
  activeProfileIndex.value = profiles.value.length - 1
  saveProfiles(profiles.value)
  saveActiveProfileIndex(activeProfileIndex.value)
  syncFormFromProfile()
  appendLog('已创建新账号，请登录')
}

/** 切换 Profile */
function switchProfile(index) {
  if (index === activeProfileIndex.value) return
  const p = profiles.value[index]
  if (!p) return
  activeProfileIndex.value = index
  saveActiveProfileIndex(index)
  syncFormFromProfile()
}

/** 从当前 Profile 同步数据到表单 */
function syncFormFromProfile() {
  const p = currentProfile.value
  if (!p) {
    // 没有 Profile，清空表单
    form.loginName = ''
    form.userId = ''
    form.sesId = ''
    form.exchangeId = '10'
    form.runTime = getNextRunTime()
    form.runCount = '10'
    form.timeSleep = '0.1'
    form.waveMode = 'optimized'
    waveModeIndex.value = 0
    remainIntegral.value = 0
    return
  }

  form.loginName = p.auth.loginName || ''
  form.userId = p.auth.userId || ''
  form.sesId = p.auth.sesId || ''
  form.exchangeId = p.config.exchangeId || '10'
  form.runTime = normalizeRunTime(p.config.runTime)
  form.runCount = p.config.runCount || '10'
  form.timeSleep = p.config.timeSleep || '0.1'
  form.waveMode = normalizeWaveMode(p.config.waveMode)

  // 同步 exchangeIndex
  const idx = exchangeOptions.findIndex(item => item.value === form.exchangeId)
  exchangeIndex.value = idx >= 0 ? idx : 1
  const modeIdx = waveModeOptions.findIndex(item => item.value === form.waveMode)
  waveModeIndex.value = modeIdx >= 0 ? modeIdx : 0

  // 同步该账号自己的积分
  remainIntegral.value = Number(p.auth.remainIntegral || 0)
}

/** 将表单数据保存回当前 Profile */
function syncProfileFromForm() {
  const p = currentProfile.value
  if (!p) return

  p.auth = p.auth || {}
  p.config = p.config || {}

  p.auth.loginName = form.loginName
  p.auth.userId = form.userId
  p.auth.sesId = form.sesId
  p.auth.isLoggedIn = Boolean(form.loginName && form.sesId)

  p.config.exchangeId = form.exchangeId
  p.config.runTime = form.runTime
  p.config.runCount = form.runCount
  p.config.timeSleep = form.timeSleep
  p.config.waveMode = normalizeWaveMode(form.waveMode)

  saveProfiles(profiles.value)
}

// ==================== 日志 ====================
/**
 * 追加日志到指定 Profile（默认当前 Profile）。
 *
 * 关键点：任务日志必须写回"发起任务的账号"，而不是"当前选中的账号"，
 * 否则两个账号同时跑任务时日志会全部串到当前账号上。
 *
 * @param {string} message 日志内容
 * @param {object} [profile] 目标 Profile，缺省为当前选中账号
 */
function appendLog(message, profile) {
  const p = profile || currentProfile.value
  if (!p) return
  const now = new Date()
  const ts = formatDateTime(now)
  const name = p.auth?.displayName || p.auth?.loginName || p.name || '未登录'
  const text = String(message)
  // 抢到票的消息加粗高亮
  const bold = text.includes('抢到') || text.includes('兑换成功')
  p.logs = p.logs || []
  p.logs.push({
    text: `[${ts}] [${name}] ${text}`,
    bold,
    // 合并多账号日志时按此字段排序
    ts: now.getTime()
  })
  // 限制日志数量，防止内存溢出
  if (p.logs.length > 200) {
    p.logs = p.logs.slice(-100)
  }
}

// ==================== 运行日志上传 ====================
/** 最近一次抢券任务运行日志摘要（来自本地 run_logs 存储，重启后可恢复） */
const latestRunLog = ref(null)
const runLogUploading = ref(false)
const runLogUploadError = ref('')
const runLogUploadId = ref('')
const runLogModalVisible = ref(false)

const runLogButtonState = computed(() => getRunLogUploadButtonState({
  latest: latestRunLog.value,
  uploading: runLogUploading.value,
  failed: Boolean(runLogUploadError.value),
  error: runLogUploadError.value
}))

const canConfirmRunLogUpload = computed(() =>
  !runLogUploading.value &&
  Boolean(latestRunLog.value) &&
  !latestRunLog.value.uploaded
)

const runLogModalConfirmText = computed(() => {
  if (runLogUploading.value) return '正在上传...'
  if (latestRunLog.value && latestRunLog.value.uploaded) return '已上传'
  return runLogUploadError.value ? '重试上传' : '确认上传'
})

const runLogModalCancelText = computed(() => (
  latestRunLog.value && latestRunLog.value.uploaded && !runLogUploading.value ? '关闭' : '取消'
))

const runLogStatusLine = computed(() => {
  if (runLogUploading.value) {
    return { kind: 'info', text: '正在上传运行日志，请稍候...' }
  }
  if (runLogUploadError.value) {
    return { kind: 'error', text: `上传失败：${runLogUploadError.value}` }
  }
  if (latestRunLog.value && latestRunLog.value.uploaded) {
    const uploadId = latestRunLog.value.upload_id || runLogUploadId.value
    return {
      kind: 'success',
      text: uploadId ? `上传成功，upload_id：${uploadId}` : '上传成功'
    }
  }
  return null
})

const runLogModalStatus = computed(() => runLogStatusLine.value)

function formatRunLogValue(value) {
  return value === null || value === undefined || value === '' ? '--' : String(value)
}

function formatRunLogTime(value) {
  if (!value) return '--'
  const date = new Date(value)
  if (Number.isNaN(date.getTime())) return String(value)
  const pad = (num) => String(num).padStart(2, '0')
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ` +
    `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`
}

function formatRunLogExchange(exchangeId) {
  const map = { '9': '2元券 (9)', '10': '4元券 (10)', '11': '6元券 (11)' }
  return map[String(exchangeId)] || formatRunLogValue(exchangeId)
}

function formatRunLogWaveMode(mode) {
  if (mode === 'standard') return '标准'
  if (mode === 'optimized') return '优化'
  return formatRunLogValue(mode)
}

function formatRunLogBreaker(reason) {
  if (!reason) return '无'
  const map = {
    success_target_reached: '达到目标成功数',
    session_expired: '会话失效',
    risk_controlled: '触发风控',
    sold_out: '已抢完',
    limit_reached: '兑换上限',
    claim_limit_reached: '领取上限',
    activity_ended: '活动结束'
  }
  return map[reason] ? `${map[reason]} (${reason})` : String(reason)
}

const runLogSummaryRows = computed(() => {
  const record = latestRunLog.value
  if (!record) return []
  const rows = []
  rows.push({
    label: '运行时间',
    value: `${formatRunLogTime(record.started_at)} ~ ${formatRunLogTime(record.finished_at)}`
  })
  rows.push({ label: '目标时间', value: formatRunLogTime(record.target_server_time) })
  rows.push({
    label: '版本/平台',
    value: `v${record.app_version || '--'} · ${record.platform === 'miniapp' ? '小程序' : formatRunLogValue(record.platform)}`
  })
  rows.push({
    label: '配置',
    value: `券类型 ${formatRunLogExchange(record.exchange_id)} · 次数 ${formatRunLogValue(record.run_count)} · ` +
      `间隔 ${formatRunLogValue(record.interval_ms)}ms · 波次 ${formatRunLogWaveMode(record.wave_mode)}`
  })
  rows.push({
    label: '枪数',
    value: `排班 ${formatRunLogValue(record.planned_shots)} · 实发 ${formatRunLogValue(record.sent_shots)} · ` +
      `取消 ${formatRunLogValue(record.cancelled_shots)}`
  })
  rows.push({ label: '成功数', value: formatRunLogValue(record.success_count) })
  rows.push({ label: '熔断原因', value: formatRunLogBreaker(record.breaker_reason) })
  rows.push({
    label: '主动停止',
    value: record.cancelled_by_caller === true ? '是' : (record.cancelled_by_caller === false ? '否' : '--')
  })
  rows.push({
    label: '记录内容',
    value: `shots ${record.shots_count ?? 0} 条 · events ${record.events_count ?? 0} 条 · ` +
      `校时源 ${record.clock_source || '--'}`
  })
  rows.push({ label: 'run_id', value: record.run_id })
  rows.push({
    label: '上传状态',
    value: record.uploaded
      ? `已上传${record.upload_id ? ` · ${record.upload_id}` : ''}`
      : '未上传'
  })
  return rows
})

/** 从本地存储恢复最近一次运行日志摘要（重启后调用） */
async function refreshLatestRunLog() {
  try {
    const latest = await latestRunLogSummary()
    const previousId = latestRunLog.value ? latestRunLog.value.run_id : ''
    if (!latest) {
      if (!runLogUploading.value) latestRunLog.value = null
      return
    }
    // 正在上传时不要被新的本地扫描结果覆盖上传中/失败状态
    if (runLogUploading.value && latest.run_id !== previousId) return
    if (latest.run_id !== previousId && !runLogUploading.value) {
      runLogUploadError.value = ''
      runLogUploadId.value = latest.uploaded ? (latest.upload_id || '') : ''
    }
    if (latest.uploaded) {
      runLogUploadId.value = latest.upload_id || runLogUploadId.value
      runLogUploadError.value = ''
    }
    latestRunLog.value = latest
  } catch {
    // 读取失败保留当前状态，不影响主流程
  }
}

function openRunLogUploadModal() {
  if (runLogUploading.value) return
  if (!latestRunLog.value || latestRunLog.value.uploaded) return
  runLogModalVisible.value = true
}

function closeRunLogUploadModal() {
  if (runLogUploading.value) return
  runLogModalVisible.value = false
}

async function confirmUploadRunLog() {
  if (runLogUploading.value) return
  const target = latestRunLog.value
  if (!target || target.uploaded) return
  const targetRunId = target.run_id
  runLogUploading.value = true
  runLogUploadError.value = ''
  try {
    const result = await uploadSavedRunLog(targetRunId, { clientId: getClientId() })
    runLogUploadId.value = result && result.upload_id ? result.upload_id : ''
    if (latestRunLog.value && latestRunLog.value.run_id === targetRunId) {
      latestRunLog.value = {
        ...latestRunLog.value,
        uploaded: true,
        upload_id: runLogUploadId.value,
        uploaded_at: result && result.uploaded_at ? result.uploaded_at : ''
      }
    }
  } catch (error) {
    runLogUploadError.value = error && error.message ? error.message : String(error || '未知错误')
  } finally {
    runLogUploading.value = false
    refreshLatestRunLog()
  }
}

// ==================== 任务操作 ====================

/** 停止当前账号的兑换任务（不影响其他账号） */
function stopProgram() {
  const p = currentProfile.value
  if (!p) return

  p.state.stopRequested = true
  const run = activeGrabRuns.get(grabRunKey(p))
  if (run) {
    run.cancel()
    saveProfiles(profiles.value)
    return
  }
  p.state.running = false
  appendLog('程序已停止', p)
  saveProfiles(profiles.value)
}

/** 启动当前账号的兑换任务（各账号独立运行，互不影响） */
async function startProgram() {
  const p = currentProfile.value
  if (!p) return

  if (p.state.running) {
    uni.showToast({ title: '该账号任务已在运行中', icon: 'none' })
    return
  }

  // 任务开始前把日志写回本账号，后续即使切换账号也不会串
  const ownerProfile = p

  try {
    syncProfileFromForm()
    const { runCount, timeSleep, waveMode, runDate } = validateInputs()

    p.state.stopRequested = false
    p.state.running = true
    const waveLabel = waveMode === 'standard'
      ? `标准模式，间隔 ${timeSleep} 秒`
      : '优化模式，前 10 枪约 100ms 间隔'
    appendLog(
      `程序已启动，将在 ${form.runTime} 执行高精度抢券，共 ${runCount} 枪（波次模式：${waveLabel}）`,
      ownerProfile
    )

    const accountKey = ownerProfile.auth.userId || ownerProfile.auth.loginName
    const runKey = grabRunKey(ownerProfile)
    const run = runGrabEngine({
      accountId: accountKey,
      credentials: {
        loginName: ownerProfile.auth.loginName,
        userId: accountKey,
        sesId: ownerProfile.auth.sesId,
        exchangeId: ownerProfile.config.exchangeId
      },
      runCount,
      timeSleep,
      targetServerMs: runDate.getTime(),
      waveMode,
      targetSuccesses: 1,
      crypto: grabCrypto,
      runLog: {
        clientId: getClientId(),
        sensitiveLiterals: [ownerProfile.auth.displayName, ownerProfile.name].filter(Boolean)
      },
      onLog: (message) => appendLog(message, ownerProfile),
      onSuccess: (success) => {
        reportGrab(success.exchangeId, accountKey, success.requestId, {
          wave_mode: success.waveMode,
          run_count: success.runCount,
          interval_ms: success.intervalMs,
          advance_ms: success.advanceMs,
          shot_index: success.shotIndex,
          rtt_ms: success.rttMs
        })
        appendLog(
          `🎉 抢到票了！request_id=${success.requestId}，正在上报统计...`,
          ownerProfile
        )
        refreshIntegral(ownerProfile)
      }
    })
    activeGrabRuns.set(runKey, run)

    try {
      const summary = await run.promise
      // 等待自动落盘完成后再刷新最近记录（不阻塞抢券引擎本身）
      try {
        if (summary && summary.runLogSaved) await summary.runLogSaved
      } catch {
        // 运行日志保存失败不影响任务结果
      }
      if (summary.breakerReason) {
        appendLog(`本次任务已熔断结束：${summary.breakerReason}`, ownerProfile)
      } else if (summary.cancelledByCaller || ownerProfile.state.stopRequested) {
        appendLog('程序已停止', ownerProfile)
      } else {
        appendLog(
          `程序执行完成：计划 ${summary.plannedShots} 枪，发射 ${summary.sentShots} 枪，成功 ${summary.successCount} 次`,
          ownerProfile
        )
      }
      if (summary.successCount > 0) fetchAndShowStats()
    } catch (error) {
      try {
        if (error && error.runLogSaved) await error.runLogSaved
      } catch {
        // 忽略
      }
      appendLog(`抢券引擎异常: ${error.message || error}`, ownerProfile)
    } finally {
      activeGrabRuns.delete(runKey)
      ownerProfile.state.running = false
      ownerProfile.state.timerId = null
      saveProfiles(profiles.value)
      refreshLatestRunLog()
    }
  } catch (error) {
    p.state.running = false
    uni.showToast({ title: error.message, icon: 'none' })
  }
}

/** 执行当前账号的每日任务工作流 */
async function runDailyTask() {
  const p = currentProfile.value
  if (!p) return

  if (!p.auth.loginName || !p.auth.sesId) {
    uni.showToast({ title: '请先登录', icon: 'none' })
    return
  }

  if (p.state.dailyTaskRunning) {
    uni.showToast({ title: '该账号每日任务正在执行中', icon: 'none' })
    return
  }

  const ownerProfile = p
  syncProfileFromForm()
  p.state.dailyTaskRunning = true
  p.state.dailyTaskDone = false
  appendLog('开始执行每日任务工作流', ownerProfile)
  try {
    const steps = await runDailyTaskWorkflow({
      loginName: ownerProfile.auth.loginName,
      sesId: ownerProfile.auth.sesId,
      log: (msg) => appendLog(msg, ownerProfile)
    })
    // 只有每一步都成功才算完成，避免部分失败也标记已做
    const ok = isDailyTaskComplete(steps)
    ownerProfile.state.dailyTaskDone = ok
    ownerProfile.state.dailyTaskDoneDate = ok ? localToday() : ''
    saveProfiles(profiles.value)
    // 每日任务后刷新积分
    await refreshIntegral(ownerProfile)
    appendLog(ok ? '每日任务执行完成' : '每日任务未全部成功，请查看上方日志', ownerProfile)
  } catch (error) {
    appendLog(`每日任务执行失败: ${error.message}`, ownerProfile)
  } finally {
    ownerProfile.state.dailyTaskRunning = false
    saveProfiles(profiles.value)
  }
}

/** 查询并刷新某账号的积分与真实姓名，写回该账号 */
async function refreshIntegral(profile) {
  const p = profile || currentProfile.value
  if (!p || !p.auth.loginName || !p.auth.sesId) return
  try {
    const userInfo = await queryUserInfo(p.auth.loginName, p.auth.sesId)
    if (userInfo && userInfo.result === '0') {
      const name = userInfo.name || userInfo.sensitive_name || ''
      if (name) p.auth.displayName = name
      p.auth.remainIntegral = parseInt(userInfo.remain_integral) || 0
      if (p === currentProfile.value) {
        remainIntegral.value = p.auth.remainIntegral
      }
      saveProfiles(profiles.value)
    }
  } catch {
    // 静默失败，不影响主流程
  }
}

/** 退出登录（当前账号） */
function logout() {
  const idx = activeProfileIndex.value
  const p = currentProfile.value
  if (!p) return
  if (p.state.running || p.state.dailyTaskRunning) {
    uni.showToast({ title: '请先停止任务后再退出登录', icon: 'none' })
    return
  }
  doLogoutSlot(idx)
  // 如果所有 Profile 都未登录，跳转到登录页
  const anyLoggedIn = profiles.value.some(profile => profile.auth.isLoggedIn)
  if (!anyLoggedIn) {
    uni.redirectTo({ url: '/pages/login/login' })
  }
}

/** 跳转到绿色出行二维码页面 */
function goQrCode() {
  const p = currentProfile.value
  if (!p || !p.auth.loginName || !p.auth.sesId) {
    uni.showToast({ title: '请先登录', icon: 'none' })
    return
  }
  uni.navigateTo({ url: '/pages/qrcode/qrcode' })
}

// ==================== 工具函数 ====================

/** 校验输入参数 */
function validateInputs() {
  const p = currentProfile.value
  if (!p) throw new Error('请先创建账号')

  const { loginName, sesId, exchangeId, runTime, runCount, timeSleep, waveMode } = form
  const mode = normalizeWaveMode(waveMode)
  if (
    !loginName ||
    !sesId ||
    !exchangeId ||
    !runTime ||
    !runCount ||
    (mode === 'standard' && !String(timeSleep ?? '').trim())
  ) {
    throw new Error('所有字段都必须填写')
  }

  const countNum = Number(runCount)
  if (!Number.isFinite(countNum) || !Number.isInteger(countNum) || countNum < 1 || countNum > 50) {
    throw new Error('运行次数必须是 1~50 之间的正整数')
  }
  const sleepRaw = String(timeSleep ?? '').trim()
  let sleepNum = 0.1
  if (sleepRaw) {
    const parsed = Number(sleepRaw)
    if (Number.isFinite(parsed)) {
      if (mode === 'standard' && parsed < 0.05) {
        throw new Error('运行间隔不能小于 0.05 秒')
      }
      // 优化模式不参与排波，历史脏值按 50ms 硬下限归一化
      sleepNum = mode === 'standard' ? parsed : Math.max(parsed, 0.05)
    } else if (mode === 'standard') {
      throw new Error('运行间隔不能小于 0.05 秒')
    } else {
      sleepNum = 0.1
    }
  } else if (mode === 'standard') {
    throw new Error('标准模式必须填写运行间隔')
  }

  const runDate = validateRunTime(runTime)
  return { runCount: countNum, timeSleep: sleepNum, waveMode: mode, runDate }
}

/** 优惠券面额切换 */
function onExchangeChange(e) {
  exchangeIndex.value = e.detail.value
  form.exchangeId = exchangeOptions[exchangeIndex.value].value
  syncProfileFromForm()
}

/** 波次模式切换 */
function onWaveModeChange(e) {
  const idx = Number(e.detail.value)
  const option = waveModeOptions[idx]
  if (!option) return
  waveModeIndex.value = idx
  form.waveMode = normalizeWaveMode(option.value)
  syncProfileFromForm()
}

// ==================== 实时统计 ====================
/**
 * 拉取一次统计数据并刷新界面，同时按服务端开关控制模块显隐。
 *
 * 拿不到数据（网络故障、域名不通、服务端返回异常）时一律隐藏：
 * 显示一个全 0 的统计面板比不显示更误导，用户会以为真的没人抢到。
 */
async function fetchAndShowStats() {
  let data = null
  try {
    data = await fetchStats()
  } catch {
    data = null
  }
  if (!data) {
    statsVisible.value = false
    return
  }
  // 服务端开关：false 时隐藏整个实时统计模块
  statsVisible.value = data.stats_enabled !== false
  if (!statsVisible.value) return

  statsOnline.value = data.online
  statsVisits.value = data.visits_today || data.peak_today || 0
  statsType9.value = data.by_type['9'] || 0
  statsType10.value = data.by_type['10'] || 0
  statsType11.value = data.by_type['11'] || 0
}

/**
 * 收集所有已登录账号的统计标识。
 *
 * 服务端按 client_id 去重，同一台手机/电脑跑多个账号时若共用一个标识，
 * 在线人数永远只有 1。这里给每个账号返回独立标识。
 */
function getLoggedInAccountKeys() {
  const keys = []
  for (const profile of profiles.value) {
    const auth = profile?.auth || {}
    if (!(auth.isLoggedIn && auth.loginName && auth.sesId)) continue
    const key = String(auth.userId || auth.loginName || '').trim()
    if (key && !keys.includes(key)) keys.push(key)
  }
  return keys
}

/**
 * 心跳 + 拉取统计。
 *
 * 服务端在线数是滑动窗口（2 分钟内有心跳才算在线），所以每次轮询
 * 必须给所有已登录账号发 open 刷新 last_seen，否则 2 分钟后自己
 * 就从在线列表里掉出去。多账号各自一条在线记录。
 */
async function pollStats() {
  const keys = getLoggedInAccountKeys()
  if (keys.length > 0) {
    await Promise.all(keys.map(k => reportOnline('open', k)))
  } else {
    await reportOnline('open')
  }
  await fetchAndShowStats()
}

/** 启动统计轮询（每 60 秒刷新一次，同时兼作心跳） */
function startStatsPolling() {
  if (!statsEnabled) return
  pollStats()
  statsTimer = setInterval(pollStats, 60000)
}

/** 停止统计轮询 */
function stopStatsPolling() {
  if (statsTimer) {
    clearInterval(statsTimer)
    statsTimer = null
  }
  const keys = getLoggedInAccountKeys()
  if (keys.length > 0) {
    keys.forEach(k => reportOffline(k))
  } else {
    reportOffline()
  }
}

// ==================== 生命周期 ====================

onLoad(async (options) => {
  // 迁移旧数据：如果存在旧的 auth/config，创建第一个 Profile
  migrateLegacyData()

  // 加载 Profile 列表
  const savedProfiles = loadProfiles()
  const savedIndex = loadActiveProfileIndex()

  if (savedProfiles.length > 0) {
    profiles.value = savedProfiles
    // 登录页回跳时指定了目标槽位，优先使用
    const slotFromQuery = options && options.slot !== undefined ? Number(options.slot) : null
    const targetIndex = slotFromQuery !== null && Number.isFinite(slotFromQuery)
      ? slotFromQuery
      : savedIndex
    activeProfileIndex.value = Math.min(Math.max(targetIndex, 0), Math.max(savedProfiles.length - 1, 0))
  } else {
    // 没有 Profile，创建一个空的
    addProfile()
    uni.showToast({ title: '请登录账号', icon: 'none' })
    return
  }

  // 清除上次退出时残留的运行标记（定时器不会跨启动恢复）；补齐旧版配置默认值
  profiles.value.forEach((profile) => {
    profile.state = profile.state || {}
    profile.state.running = false
    profile.state.dailyTaskRunning = false
    profile.state.stopRequested = false
    profile.state.timerId = null
    profile.config = profile.config || {}
    profile.config.waveMode = normalizeWaveMode(profile.config.waveMode)
    profile.config.runTime = normalizeRunTime(profile.config.runTime)
    if (!profile.config.timeSleep) profile.config.timeSleep = '0.1'
  })

  // 同步当前 Profile 到表单
  syncFormFromProfile()

  // 恢复每个账号的每日任务完成状态（只认今天的记录）
  const today = localToday()
  profiles.value.forEach((profile) => {
    profile.state = profile.state || {}
    profile.state.dailyTaskDone = Boolean(profile.state.dailyTaskDoneDate === today)
  })

  // 刷新所有已登录账号的积分/姓名，让每个槽位都能显示自己的积分
  await Promise.all(
    profiles.value
      .filter(profile => profile.auth?.isLoggedIn && profile.auth?.loginName && profile.auth?.sesId)
      .map(profile => refreshIntegral(profile))
  )

  saveProfiles(profiles.value)
  syncFormFromProfile()

  startStatsPolling()

  // 重启后从本地存储恢复最近一次抢券运行日志摘要及上传状态
  refreshLatestRunLog()

  // 登录进来自动检查并补齐每日任务（后台执行，不阻塞界面）
  autoRunDailyTasks()
})

/**
 * 登录后自动检查每日任务。
 *
 * U042 接口没有「只查询不执行」的模式，所以只能真的执行一遍来确认完成。
 * 因此这里只对「今天还没做过」的已登录账号执行，避免重复消耗。
 * 多个账号串行执行，避免同一时间打太多请求。
 */
async function autoRunDailyTasks() {
  const today = localToday()
  const targets = profiles.value.filter(profile =>
    profile.auth?.isLoggedIn &&
    profile.auth?.loginName &&
    profile.auth?.sesId &&
    profile.state?.dailyTaskDoneDate !== today &&
    !profile.state?.dailyTaskRunning
  )
  if (targets.length === 0) return

  for (const profile of targets) {
    // 执行期间可能被用户切走，这里直接操作 ownerProfile，不依赖当前选中项
    const ownerProfile = profile
    try {
      ownerProfile.state.dailyTaskRunning = true
      appendLog('自动执行每日任务', ownerProfile)
      const steps = await runDailyTaskWorkflow({
        loginName: ownerProfile.auth.loginName,
        sesId: ownerProfile.auth.sesId,
        log: (msg) => appendLog(msg, ownerProfile)
      })
      const ok = isDailyTaskComplete(steps)
      ownerProfile.state.dailyTaskDone = ok
      ownerProfile.state.dailyTaskDoneDate = ok ? today : ''
      appendLog(ok ? '每日任务已完成' : '每日任务未全部成功', ownerProfile)
      await refreshIntegral(ownerProfile)
    } catch (error) {
      appendLog(`自动执行每日任务失败: ${error.message}`, ownerProfile)
    } finally {
      ownerProfile.state.dailyTaskRunning = false
      saveProfiles(profiles.value)
    }
  }
}

/** 迁移旧版本数据到 Profile 结构 */
function migrateLegacyData() {
  const oldProfiles = loadProfiles()
  if (oldProfiles.length > 0) return // 已有 Profile 数据，无需迁移

  const auth = loadAuth()
  const config = loadConfig()

  if (!auth || !auth.loginName) return // 没有旧数据

  // 创建第一个 Profile，迁移旧数据
  const migratedProfile = {
    id: 'profile_1',
    name: '账号1',
    auth: {
      loginName: auth.loginName || '',
      userId: auth.userId || auth.loginName || '',
      sesId: auth.sesId || '',
      isLoggedIn: auth.isLoggedIn || false,
      displayName: auth.displayName || '',
      remainIntegral: Number(auth.remainIntegral || 0)
    },
    config: {
      exchangeId: config.exchangeId || '10',
      runTime: normalizeRunTime(config.runTime),
      runCount: config.runCount || '10',
      timeSleep: config.timeSleep || '0.1',
      waveMode: normalizeWaveMode(config.waveMode)
    },
    state: {
      running: false,
      stopRequested: false,
      dailyTaskRunning: false,
      dailyTaskDone: config.dailyTaskDoneDate === localToday(),
      dailyTaskDoneDate: config.dailyTaskDoneDate || '',
      timerId: null
    },
    logs: []
  }

  profiles.value = [migratedProfile]
  activeProfileIndex.value = 0
  saveProfiles(profiles.value)
  saveActiveProfileIndex(0)
}

onUnload(() => {
  activeGrabRuns.forEach((run) => {
    try {
      run.cancel()
    } catch {
      // 忽略
    }
  })
  activeGrabRuns.clear()
  stopStatsPolling()
})

// ==================== 监听 ====================
/** 表单数据变化时自动保存到当前 Profile */
watch(form, () => { syncProfileFromForm() }, { deep: true })
</script>

<style scoped>
.page {
  min-height: 100vh;
  padding: 24rpx;
  box-sizing: border-box;
  background: #f8f9fa;
  font-family: "Google Sans", "Roboto", -apple-system, "PingFang SC",
               "Hiragino Sans GB", "Microsoft YaHei", sans-serif;
}

/* ---------- 顶部横幅 ---------- */
.hero {
  margin-bottom: 20rpx;
  border-radius: 28rpx;
  overflow: hidden;
  box-shadow: 0 1px 2px rgba(60,64,67,.3), 0 2px 6px 2px rgba(60,64,67,.15);
}

.hero-image {
  width: 100%;
  display: block;
}

.disclaimer {
  text-align: center;
  font-size: 22rpx;
  color: #9aa0a6;
  margin-bottom: 24rpx;
  letter-spacing: 2rpx;
}

/* ---------- 账号槽位（3 个圆形头像横排） ---------- */
.accounts-card {
  padding: 28rpx 24rpx;
}

.accounts-row {
  display: flex;
  flex-direction: row;
  gap: 12rpx;
}

.account-slot {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: row;
  align-items: center;
  gap: 10rpx;
  padding: 10rpx 8rpx;
  border-radius: 20rpx;
  box-sizing: border-box;
}

.account-slot.active {
  background: rgba(26, 115, 232, 0.06);
}

/* 头像容器：承载圆形头像与右上角红叉 */
.avatar-wrap {
  position: relative;
  width: 96rpx;
  height: 96rpx;
  flex-shrink: 0;
}

/* 已登录头像：蓝色实心圆 + 首字 */
.avatar {
  width: 96rpx;
  height: 96rpx;
  border-radius: 50%;
  display: flex;
  align-items: center;
  justify-content: center;
  position: relative;
  box-sizing: border-box;
}

.avatar-filled {
  background: #1a73e8;
  border: 3rpx solid #1a73e8;
}

.avatar-text {
  color: #ffffff;
  font-size: 40rpx;
  font-weight: 700;
  line-height: 1;
}

/* 未登录 / 空槽：灰色虚线圆 + 加号 */
.avatar-empty {
  background: #f1f3f4;
  border: 3rpx dashed #bdc1c6;
}

.avatar-plus {
  color: #9aa0a6;
  font-size: 44rpx;
  font-weight: 300;
  line-height: 1;
}

/* 绿色在线小圆点 */
.badge-dot {
  position: absolute;
  right: 0;
  bottom: 0;
  width: 22rpx;
  height: 22rpx;
  border-radius: 50%;
  background: #34a853;
  border: 3rpx solid #ffffff;
  box-sizing: border-box;
}

/* 右上角红色 × */
.close-x {
  position: absolute;
  top: -4rpx;
  right: -4rpx;
  width: 36rpx;
  height: 36rpx;
  border-radius: 50%;
  background: #F56C6C;
  border: 3rpx solid #ffffff;
  display: flex;
  align-items: center;
  justify-content: center;
  box-sizing: border-box;
}

.close-x-text {
  color: #ffffff;
  font-size: 24rpx;
  font-weight: 700;
  line-height: 1;
}

/* 右侧四行信息：名称 / 积分 / 每日任务 / 运行状态 */
.slot-info {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2rpx;
}

.slot-line {
  font-size: 20rpx;
  line-height: 1.3;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.slot-name {
  font-size: 22rpx;
  font-weight: 600;
  color: #1f1f1f;
}

.slot-integral {
  font-size: 20rpx;
  color: #67C23A;
  font-weight: 600;
}

/* 未登录槽位的积分占位 */
.slot-integral-empty {
  color: #9aa0a6 !important;
  font-weight: 500;
}

.slot-name-empty {
  font-size: 22rpx;
  font-weight: 500;
  color: #5f6368;
}

.slot-task {
  color: #5f6368;
}

.slot-run {
  font-size: 20rpx;
  font-weight: 600;
}

/* ---------- 卡片通用 ---------- */
.card {
  background: #ffffff;
  border-radius: 28rpx;
  padding: 32rpx;
  margin-bottom: 24rpx;
  box-shadow: 0 1px 2px rgba(60,64,67,.3), 0 2px 6px 2px rgba(60,64,67,.15);
}

.card-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 24rpx;
}

.title {
  font-size: 28rpx;
  font-weight: 500;
  color: #1f1f1f;
  letter-spacing: 0.2rpx;
}

/* ---------- 登录状态卡片 ---------- */
.status-card {
  display: flex;
  flex-direction: column;
  gap: 20rpx;
}

.status-head {
  display: flex;
  align-items: center;
  gap: 24rpx;
}

.status-avatar {
  width: 96rpx;
  height: 96rpx;
  border-radius: 50%;
  background: rgba(26, 115, 232, 0.12);
  display: flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
}

.status-avatar-text {
  font-size: 40rpx;
  font-weight: 600;
  color: #1a73e8;
}

.status-meta {
  flex: 1;
  display: flex;
  flex-direction: column;
  gap: 8rpx;
}

.status-user {
  display: flex;
  align-items: center;
  gap: 12rpx;
}

.status-name {
  font-size: 32rpx;
  font-weight: 600;
  color: #1f1f1f;
}

.status-integral {
  font-size: 24rpx;
  color: #1e8e3e;
  font-weight: 500;
}

/* Material chip */
.chip {
  display: inline-flex;
  align-items: center;
  padding: 4rpx 16rpx;
  border-radius: 9999rpx;
  font-size: 22rpx;
  font-weight: 600;
  letter-spacing: 0.5rpx;
}

.chip-ok {
  background: rgba(30, 142, 62, 0.12);
  color: #1e8e3e;
}

.chip-bad {
  background: rgba(217, 48, 37, 0.12);
  color: #d93025;
}

/* ---------- 每日任务完成状态 ---------- */

/* ---------- 表单字段 ---------- */
.field {
  margin-bottom: 24rpx;
}

.field.inline {
  display: flex;
  gap: 20rpx;
}

.half {
  flex: 1;
}

.label {
  font-size: 24rpx;
  color: #5f6368;
  margin-bottom: 12rpx;
  display: block;
}

.input {
  width: 100%;
  height: 92rpx;
  padding: 0 28rpx;
  background: #ffffff;
  border: 1.5rpx solid #dadce0;
  border-radius: 16rpx;
  font-size: 28rpx;
  color: #1f1f1f;
  box-sizing: border-box;
}

.input:focus {
  border-color: #1a73e8;
  border-width: 2rpx;
}

.input-disabled {
  background: #f1f3f4;
  color: #9aa0a6;
}

.wave-mode-hint {
  display: block;
  margin-top: 10rpx;
  font-size: 21rpx;
  line-height: 1.45;
  color: #5f6368;
}

.input-value {
  color: #1f1f1f;
}

.picker {
  display: flex;
  align-items: center;
  justify-content: space-between;
}

.picker-arrow {
  color: #5f6368;
  font-size: 24rpx;
}

/* ---------- 按钮 ---------- */
.actions {
  margin-top: 32rpx;
}

.action-row {
  display: flex;
  gap: 20rpx;
  margin-bottom: 20rpx;
}

.action-row:last-child {
  margin-bottom: 0;
}

.btn {
  height: 92rpx;
  border-radius: 9999rpx;
  font-size: 28rpx;
  font-weight: 600;
  letter-spacing: 0.4rpx;
  display: flex;
  align-items: center;
  justify-content: center;
  box-sizing: border-box;
  border: none;
}

.btn-primary {
  background: #1a73e8;
  color: #fff;
  box-shadow: 0 1rpx 2rpx rgba(60,64,67,.30), 0 2rpx 6rpx 2rpx rgba(60,64,67,.15);
}

.btn-fill-error {
  background: #d93025;
  color: #fff;
}

.btn-outline {
  background: transparent;
  color: #1a73e8;
  border: 1.5rpx solid #dadce0;
}

.btn-outline-danger {
  background: transparent;
  color: #d93025;
  border: 1.5rpx solid #d93025;
}

.btn-success {
  background: #1e8e3e;
  color: #fff;
}

.btn:disabled {
  opacity: 0.5;
}

.flex-1 {
  flex: 1;
}

/* ---------- 实时统计 ---------- */
.stats-grid {
  display: flex;
  gap: 12rpx;
}

.stat-card {
  flex: 1;
  background: #f1f3f4;
  border-radius: 16rpx;
  padding: 16rpx 8rpx;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 6rpx;
}

.stat-label {
  font-size: 20rpx;
  color: #5f6368;
  font-weight: 500;
}

.stat-value {
  font-size: 36rpx;
  font-weight: 700;
  color: #1f1f1f;
}

/* ---------- 日志 ---------- */
.log-box {
  height: 400rpx;
  background: #f8f9fa;
  border-radius: 16rpx;
  padding: 20rpx;
  box-sizing: border-box;
}

.log-line {
  font-size: 22rpx;
  color: #444746;
  line-height: 1.6;
  margin-bottom: 8rpx;
  word-break: break-all;
}

/* 抢到票 / 兑换成功的日志加粗高亮 */
.log-line-bold {
  font-weight: 700;
  color: #67C23A;
}

/* 日志范围切换按钮 */
.log-head-actions {
  display: flex;
  align-items: center;
  gap: 12rpx;
  flex-shrink: 0;
}

.log-filter {
  padding: 6rpx 20rpx;
  border-radius: 9999rpx;
  background: #f1f3f4;
}

.log-filter-text {
  font-size: 22rpx;
  color: #1a73e8;
  font-weight: 600;
}

/* 运行日志上传按钮 */
.run-log-upload-btn {
  margin: 0;
  padding: 0 20rpx;
  height: 52rpx;
  line-height: 52rpx;
  border-radius: 9999rpx;
  background: #1a73e8;
  color: #ffffff;
  font-size: 22rpx;
  font-weight: 600;
  border: none;
  box-sizing: border-box;
}

.run-log-upload-btn::after {
  border: none;
}

.run-log-upload-btn[disabled],
.run-log-upload-btn-disabled {
  background: #e8eaed !important;
  color: #9aa0a6 !important;
  opacity: 1;
}

.run-log-status-line {
  font-size: 21rpx;
  line-height: 1.45;
  margin: -8rpx 0 14rpx;
  word-break: break-all;
}

.run-log-status-info {
  color: #1a73e8;
}

.run-log-status-success {
  color: #1e8e3e;
}

.run-log-status-error {
  color: #d93025;
}

/* 日志空状态 */
.log-empty {
  font-size: 22rpx;
  color: #9aa0a6;
  text-align: center;
  padding: 40rpx 0;
}

/* ---------- 运行日志上传确认弹窗 ---------- */
.modal-mask {
  position: fixed;
  top: 0;
  right: 0;
  bottom: 0;
  left: 0;
  z-index: 999;
  background: rgba(32, 33, 36, 0.45);
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 32rpx;
  box-sizing: border-box;
}

.modal-card {
  width: 100%;
  max-width: 680rpx;
  max-height: 86vh;
  background: #ffffff;
  border-radius: 28rpx;
  padding: 32rpx;
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  box-shadow: 0 8rpx 32rpx rgba(0, 0, 0, 0.18);
}

.modal-title {
  font-size: 32rpx;
  font-weight: 600;
  color: #1f1f1f;
  margin-bottom: 10rpx;
}

.modal-subtitle {
  font-size: 23rpx;
  line-height: 1.5;
  color: #5f6368;
  margin-bottom: 20rpx;
}

.modal-summary {
  max-height: 40vh;
  background: #f8f9fa;
  border-radius: 16rpx;
  padding: 16rpx 20rpx;
  box-sizing: border-box;
}

.run-log-summary-row {
  display: flex;
  align-items: flex-start;
  padding: 8rpx 0;
  border-bottom: 1rpx solid #eceff1;
}

.run-log-summary-row:last-child {
  border-bottom: none;
}

.run-log-summary-label {
  width: 150rpx;
  flex-shrink: 0;
  font-size: 22rpx;
  color: #5f6368;
  line-height: 1.5;
}

.run-log-summary-value {
  flex: 1;
  min-width: 0;
  font-size: 22rpx;
  color: #1f1f1f;
  line-height: 1.5;
  word-break: break-all;
}

.run-log-privacy {
  margin-top: 18rpx;
  padding: 18rpx 20rpx;
  background: #f8f9fa;
  border-radius: 16rpx;
  display: flex;
  flex-direction: column;
  gap: 8rpx;
}

.run-log-privacy-title {
  font-size: 23rpx;
  font-weight: 600;
  color: #1f1f1f;
}

.run-log-privacy-text {
  font-size: 21rpx;
  line-height: 1.55;
  color: #5f6368;
}

.run-log-upload-status {
  margin-top: 16rpx;
  font-size: 22rpx;
  line-height: 1.45;
  word-break: break-all;
}

.modal-actions {
  display: flex;
  gap: 20rpx;
  margin-top: 24rpx;
}

.modal-actions .btn {
  height: 80rpx;
  font-size: 26rpx;
}
</style>
