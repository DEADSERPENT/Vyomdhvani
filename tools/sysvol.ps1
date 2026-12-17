# Read or set the Windows default render endpoint volume (0..100) for sync testing.  usage: sysvol.ps1 [-Set 30]
param([int]$Set = -1)
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
[Guid("5CDF2C82-841E-4546-9722-0CF74078229A"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IAudioEndpointVolume { int _0(); int _1(); int _2(); int _3(); int SetMasterVolumeLevelScalar(float f, Guid g); int _5(); int GetMasterVolumeLevelScalar(out float f); }
[Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDevice { int Activate(ref Guid id, int ctx, IntPtr p, [MarshalAs(UnmanagedType.IUnknown)] out object o); }
[Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDeviceEnumerator { int _0(); int GetDefaultAudioEndpoint(int flow, int role, out IMMDevice d); }
[ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")] class MMDeviceEnumerator {}
public static class SysVol {
  static IAudioEndpointVolume Ep() { var e = (IMMDeviceEnumerator)new MMDeviceEnumerator(); IMMDevice d; e.GetDefaultAudioEndpoint(0, 1, out d); var g = typeof(IAudioEndpointVolume).GUID; object o; d.Activate(ref g, 23, IntPtr.Zero, out o); return (IAudioEndpointVolume)o; }
  public static int Get() { float f; Ep().GetMasterVolumeLevelScalar(out f); return (int)Math.Round(f * 100); }
  public static void Set(int p) { Ep().SetMasterVolumeLevelScalar(p / 100f, Guid.Empty); }
}
'@
if ($Set -ge 0) { [SysVol]::Set($Set) }
[SysVol]::Get()
