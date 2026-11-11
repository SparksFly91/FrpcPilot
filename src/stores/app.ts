import { defineStore } from "pinia"
import { convertFileSrc } from "@tauri-apps/api/core"
import { preferences } from "@/utils/preferences"
import { chooseCustomBackground as chooseCustomBackgroundFile, getCustomBackground } from "@/api/background"
import { antdLocales, DEFAULT_LANGUAGE, isLanguage, languageOptions, setI18nLanguage, type Language } from "@/i18n"
import {
  DEFAULT_BACKGROUND,
  getBackgroundUrl,
  type BackgroundKey,
} from "@/config/backgrounds"
import { isTauri } from "@/utils/window"

/** Frpc 运行状态 */
export type RunStatus = "running" | "error" | "stopped"
export type ThemeMode = "light" | "dark" | "system"

/**
 * 全局应用配置：语言、主题、窗口背景、Frpc 运行状态
 */
export const useAppStore = defineStore("app", () => {
  // 安装目录内的持久化设置
  const language = useStorage<Language>("frpcpilot:language", DEFAULT_LANGUAGE, preferences)
  if (!isLanguage(language.value)) language.value = DEFAULT_LANGUAGE

  const sidebarCollapsed = useStorage("frpcpilot:sidebar-collapsed", false, preferences)

  // 兼容旧版保存的 "dark" / 空浅色值，并支持跟随操作系统主题。
  const themePreference = useStorage<ThemeMode | "">("frpcpilot:theme", "system", preferences)
  const preferredDark = usePreferredDark()
  const themeMode = computed<ThemeMode>({
    get: () => {
      if (themePreference.value === "dark" || themePreference.value === "system") return themePreference.value
      return "light"
    },
    set: (value) => { themePreference.value = value },
  })
  const isDark = computed({
    get: () => themeMode.value === "dark" || (themeMode.value === "system" && preferredDark.value),
    set: (value: boolean) => { themeMode.value = value ? "dark" : "light" },
  })
  function toggleDark() {
    themeMode.value = isDark.value ? "light" : "dark"
  }

  watchEffect(() => {
    document.documentElement.classList.toggle("dark", isDark.value)
  })

  // 窗口背景图片（持久化）
  const background = useStorage<BackgroundKey>("frpcpilot:background", DEFAULT_BACKGROUND, preferences)
  const customBackgroundPath = ref("")
  const customBackgroundRevision = ref(0)
  const customBackgroundUrl = computed(() => {
    if (!customBackgroundPath.value) return ""
    return `${convertFileSrc(customBackgroundPath.value)}?v=${customBackgroundRevision.value}`
  })
  const backgroundUrl = computed(() => background.value === "custom" ? customBackgroundUrl.value : getBackgroundUrl(background.value))

  async function loadCustomBackground() {
    if (!isTauri()) return
    try {
      customBackgroundPath.value = (await getCustomBackground()) ?? ""
      customBackgroundRevision.value = Date.now()
    } catch (error) {
      console.error("Failed to load custom background", error)
    }
  }

  async function chooseCustomBackground() {
    if (!isTauri()) throw new Error("自定义背景图片仅在桌面应用中可用")
    const path = await chooseCustomBackgroundFile()
    if (!path) return false
    customBackgroundPath.value = path
    customBackgroundRevision.value = Date.now()
    background.value = "custom"
    return true
  }

  void loadCustomBackground()

  // 把背景图同步到 <html>（整窗背景，避免元素高度误差造成的上下留白）
  watchEffect(() => {
    const root = document.documentElement
    const url = backgroundUrl.value
    if (url) {
      root.style.setProperty("--app-bg-image", `url('${url}')`)
      root.classList.add("has-bg-image")
    } else {
      root.classList.remove("has-bg-image")
      root.style.removeProperty("--app-bg-image")
    }
  })

  // 磨砂玻璃透明度（0 - 100，数值越大越透明，持久化）
  const cardTransparency = useStorage<number>("frpcpilot:card-transparency", 55, preferences)
  const modalTransparency = useStorage<number>("frpcpilot:modal-transparency", 38, preferences)
  const backgroundOverlayTransparency = useStorage<number>("frpcpilot:background-overlay-transparency", 82, preferences)

  /** 透明度百分比 → 背景 alpha（越大越透明，alpha 越小；并做范围兜底） */
  function alphaFromTransparency(value: number) {
    const percent = Math.min(100, Math.max(0, Number(value) || 0))
    return (100 - percent) / 100
  }

  const cardAlpha = computed(() => alphaFromTransparency(cardTransparency.value))
  const modalAlpha = computed(() => alphaFromTransparency(modalTransparency.value))
  const backgroundOverlayAlpha = computed(() => alphaFromTransparency(backgroundOverlayTransparency.value))

  // 把透明度实时写入 <html> 的 CSS 变量，供磨砂玻璃样式（卡片 / 弹窗）即时生效
  watchEffect(() => {
    const root = document.documentElement
    root.style.setProperty("--app-card-alpha", String(cardAlpha.value))
    root.style.setProperty("--app-card-alpha-hover", String(Math.min(cardAlpha.value + 0.15, 0.95)))
    root.style.setProperty("--app-modal-alpha", String(modalAlpha.value))
    root.style.setProperty("--app-background-overlay-alpha", String(backgroundOverlayAlpha.value))
  })

  // Frpc 运行状态（后续由后端驱动）
  const runStatus = ref<RunStatus>("stopped")

  // Ant Design Vue 组件库语言包
  const antdLocale = computed(() => antdLocales[language.value] ?? antdLocales[DEFAULT_LANGUAGE])

  // 语言变化时同步到 vue-i18n
  watch(
    language,
    (value) => setI18nLanguage(value),
    { immediate: true },
  )

  function setLanguage(value: Language) {
    language.value = value
  }

  function toggleLanguage() {
    const index = languageOptions.findIndex((option) => option.key === language.value)
    language.value = languageOptions[(index + 1) % languageOptions.length]!.key
  }

  function setBackground(value: BackgroundKey) {
    background.value = value
  }

  return {
    language,
    sidebarCollapsed,
    isDark,
    themeMode,
    toggleDark,
    background,
    backgroundUrl,
    customBackgroundUrl,
    chooseCustomBackground,
    cardTransparency,
    modalTransparency,
    backgroundOverlayTransparency,
    runStatus,
    antdLocale,
    setLanguage,
    toggleLanguage,
    setBackground,
  }
})
