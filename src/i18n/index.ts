import { createI18n } from "vue-i18n"
import zhCN from "./locales/zh-CN.json"
import enUS from "./locales/en-US.json"
import zhTW from "./locales/zh-TW.json"
import jaJP from "./locales/ja-JP.json"
import deDE from "./locales/de-DE.json"
import frFR from "./locales/fr-FR.json"
import esES from "./locales/es-ES.json"
import type { Locale } from "ant-design-vue/es/locale"
import antdZhCN from "ant-design-vue/es/locale/zh_CN"
import antdEnUS from "ant-design-vue/es/locale/en_US"
import antdZhTW from "ant-design-vue/es/locale/zh_TW"
import antdJaJP from "ant-design-vue/es/locale/ja_JP"
import antdDeDE from "ant-design-vue/es/locale/de_DE"
import antdFrFR from "ant-design-vue/es/locale/fr_FR"
import antdEsES from "ant-design-vue/es/locale/es_ES"

/** 支持的语言类型 */
export type Language = keyof typeof messages

/** 全部语言包 */
export const messages = {
  "zh-CN": zhCN,
  "en-US": enUS,
  "zh-TW": zhTW,
  "ja-JP": jaJP,
  "de-DE": deDE,
  "fr-FR": frFR,
  "es-ES": esES,
}

/** 可选语言列表（用于语言切换下拉） */
export const languageOptions: { key: Language; label: string }[] = [
  { key: "zh-CN", label: "简体中文" },
  { key: "zh-TW", label: "繁體中文" },
  { key: "en-US", label: "English" },
  { key: "ja-JP", label: "日本語" },
  { key: "de-DE", label: "Deutsch" },
  { key: "fr-FR", label: "Français" },
  { key: "es-ES", label: "Español" },
]

/** 组件库与应用文案使用同一语言，避免确认、空状态等显示为英文。 */
export const antdLocales: Record<Language, Locale> = {
  "zh-CN": antdZhCN,
  "zh-TW": antdZhTW,
  "en-US": antdEnUS,
  "ja-JP": antdJaJP,
  "de-DE": antdDeDE,
  "fr-FR": antdFrFR,
  "es-ES": antdEsES,
}

export const DEFAULT_LANGUAGE: Language = "zh-CN"

export function isLanguage(value: unknown): value is Language {
  return typeof value === "string" && Object.prototype.hasOwnProperty.call(messages, value)
}

export const i18n = createI18n({
  legacy: false, // 使用组合式 API
  globalInjection: true, // 允许在模板中使用 $t
  locale: DEFAULT_LANGUAGE,
  fallbackLocale: "en-US",
  messages,
})

/** 切换全局语言 */
export function setI18nLanguage(language: Language) {
  i18n.global.locale.value = language
  document.documentElement.lang = language
}

/** 在非组件环境（如路由守卫、store）中获取翻译函数 */
export function translate(key: string, params?: Record<string, unknown>) {
  return i18n.global.t(key, params ?? {})
}

export default i18n
