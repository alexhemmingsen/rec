// Typed wrappers around the Rust commands in src-tauri/src/commands.rs.

import { invoke } from "@tauri-apps/api/core";
import type { Platform } from "./shortcut";

export type Permission = "granted" | "notGranted" | "notRequired";
/** What Rec records besides the screen. */
export type Device = "microphone" | "camera";
export type Phase = "idle" | "selecting" | "recording" | "finishing";

export interface AppInfo {
  platform: Platform;
  version: string;
  shortcut: string;
  /** The keys that stop a recording: the start shortcut unless changed. */
  stopShortcut: string;
  /** The keys that turn the pen on and off while recording; null if the start or stop shortcut uses them. */
  penShortcut: string | null;
  saveDir: string;
  saveDirIsDefault: boolean;
  checkForUpdates: boolean;
  onboardingComplete: boolean;
  openAtLogin: boolean;
  /** Pen lines stay until the recording stops, instead of fading. */
  annotationsStay: boolean;
  /** Seconds a pen line stays before it fades (1–60). */
  annotationDelaySecs: number;
  /** The microphone and camera buttons beside the Stop pill, as you left them. */
  microphone: boolean;
  camera: boolean;
  /** Screen Recording permission. */
  permission: Permission;
  microphonePermission: Permission;
  cameraPermission: Permission;
  recordingSupported: boolean;
  phase: Phase;
}

export interface HistoryItem {
  id: string;
  path: string;
  createdAt: string;
  durationSecs: number;
  width: number;
  height: number;
  thumbnail: string | null;
  missing: boolean;
  sizeBytes: number | null;
}

export interface FfmpegStatus {
  found: boolean;
  path: string | null;
  installCommand: string;
}

export interface UpdateInfo {
  version: string;
  notes: string | null;
}

export interface RecordingError {
  message: string;
  permission: boolean;
}

/** Sent to the Stop pill as a recording starts. */
export interface PillStarted {
  startedAtMs: number;
  microphone: boolean;
  camera: boolean;
}

/** The microphone's or camera's button: on or off, and why it went off by itself. */
export interface DeviceState {
  on: boolean;
  error: string | null;
}

export const api = {
  appInfo: () => invoke<AppInfo>("get_app_info"),
  setShortcut: (accelerator: string) => invoke<AppInfo>("set_shortcut", { accelerator }),
  setStopShortcut: (accelerator: string) => invoke<AppInfo>("set_stop_shortcut", { accelerator }),
  setShortcutSuspended: (suspended: boolean) => invoke<void>("set_shortcut_suspended", { suspended }),
  chooseSaveDir: () => invoke<AppInfo>("choose_save_dir"),
  resetSaveDir: () => invoke<AppInfo>("reset_save_dir"),
  setOpenAtLogin: (enabled: boolean) => invoke<AppInfo>("set_open_at_login", { enabled }),
  setCheckForUpdates: (enabled: boolean) => invoke<AppInfo>("set_check_for_updates", { enabled }),
  setAnnotationsStay: (stay: boolean) => invoke<AppInfo>("set_annotations_stay", { stay }),
  setAnnotationDelay: (secs: number) => invoke<AppInfo>("set_annotation_delay", { secs }),
  completeOnboarding: () => invoke<AppInfo>("complete_onboarding"),
  permissionStatus: () => invoke<Permission>("permission_status"),
  requestScreenPermission: () => invoke<Permission>("request_screen_permission"),
  /** Onboarding: a throwaway capture, so macOS asks its screen-capture question now. */
  warmUpCapture: () => invoke<void>("warm_up_capture"),
  openPermissionSettings: () => invoke<void>("open_permission_settings"),
  devicePermission: (device: Device) => invoke<Permission>("device_permission", { device }),
  /** macOS's prompt the first time; System Settings once it's been refused. */
  requestDevicePermission: (device: Device) => invoke<Permission>("request_device_permission", { device }),
  openDeviceSettings: (device: Device) => invoke<void>("open_device_settings", { device }),
  setPen: (on: boolean) => invoke<void>("set_pen", { on }),
  /** Resolves to whether the microphone is on; rejects with why it couldn't start. */
  setMicrophone: (on: boolean) => invoke<boolean>("set_microphone", { on }),
  setCamera: (on: boolean) => invoke<void>("set_camera", { on }),
  /** The drawing window couldn't open the camera. */
  cameraFailed: (reason: string) => invoke<void>("camera_failed", { reason }),
  relaunch: () => invoke<void>("relaunch"),
  checkFfmpeg: () => invoke<FfmpegStatus>("check_ffmpeg"),
  installFfmpeg: () => invoke<void>("install_ffmpeg"),
  copyText: (text: string) => invoke<void>("copy_text", { text }),
  listHistory: () => invoke<HistoryItem[]>("list_history"),
  copyRecordingPath: (id: string) => invoke<void>("copy_recording_path", { id }),
  openRecording: (id: string) => invoke<void>("open_recording", { id }),
  revealRecording: (id: string) => invoke<void>("reveal_recording", { id }),
  deleteRecording: (id: string) => invoke<void>("delete_recording", { id }),
  startRecording: (displayId: number, r: { x: number; y: number; width: number; height: number }) =>
    invoke<void>("start_recording", { displayId, ...r }),
  cancelSelection: () => invoke<void>("cancel_selection"),
  uiLog: (message: string) => invoke<void>("ui_log", { message }).catch(() => {}),
  stopRecording: () => invoke<HistoryItem>("stop_recording"),
  pillDone: () => invoke<void>("pill_done"),
  recordingStartedAt: () => invoke<number | null>("recording_started_at"),
  checkForUpdate: () => invoke<UpdateInfo | null>("check_for_update"),
  installUpdate: () => invoke<void>("install_update"),
};

/** Error text from a rejected command. */
export function errorText(e: unknown): string {
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  return String(e);
}
