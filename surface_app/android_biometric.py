"""android.hardware.biometrics: the session phone has no biometric sensor and no screen lock.

BiometricManager reports that, and BiometricPrompt.authenticate answers the app's callback with the error a
phone without a sensor or credential gives. No prompt is shown and authentication never succeeds.
"""
from .native import Widget

PREFIX = 'Landroid/hardware/biometrics/'
PROMPT = PREFIX+'BiometricPrompt;'
BUILDER = PREFIX+'BiometricPrompt$Builder;'
CALLBACK = PREFIX+'BiometricPrompt$AuthenticationCallback;'
MANAGER = PREFIX+'BiometricManager;'
DEVICE_CREDENTIAL = 0x8000
BIOMETRIC_WEAK = 0xff
# BiometricManager / BiometricPrompt error codes.
HW_NOT_PRESENT, NONE_ENROLLED, NO_DEVICE_CREDENTIAL = 12, 11, 14


def unavailable(authenticators):
    """The error for the requested authenticators when the phone has neither a sensor nor a credential."""
    if authenticators&DEVICE_CREDENTIAL:
        return NONE_ENROLLED if not authenticators&BIOMETRIC_WEAK else NO_DEVICE_CREDENTIAL
    return HW_NOT_PRESENT


def invoke(vm, owner, name, args, depth):
    obj = args[0] if args else None
    if owner==BUILDER and isinstance(obj,Widget):
        if name=='<init>':
            return None
        if name=='build':
            return Widget(PROMPT,fields=dict(obj.fields))
        if name.startswith('set'):
            obj.fields[name] = args[1:]
            return obj  # Builder setters chain.
        return NotImplemented
    if owner==MANAGER and name=='canAuthenticate':
        return unavailable(args[1] if len(args)>1 else BIOMETRIC_WEAK)
    if owner==PROMPT and name=='authenticate' and isinstance(obj,Widget):
        callback = next((v for v in reversed(args[1:]) if isinstance(v,Widget) and vm.is_kind(v.kind,CALLBACK)),None)
        if callback is None:
            raise ValueError('BiometricPrompt.authenticate without a callback')
        allowed = obj.fields.get('setAllowedAuthenticators',(BIOMETRIC_WEAK,))[0]
        if obj.fields.get('setDeviceCredentialAllowed',(0,))[0]:
            allowed |= DEVICE_CREDENTIAL
        code = unavailable(allowed)
        message = {HW_NOT_PRESENT:'No biometric hardware',NO_DEVICE_CREDENTIAL:'No device credential set',
                   NONE_ENROLLED:'No biometrics or device credential enrolled'}[code]
        from .android_dispatch import override
        def answer():
            override(vm,callback,'onAuthenticationError','V',('I','Ljava/lang/CharSequence;'),[code,message],0)
        if getattr(vm,'launching',0):
            vm.after_launch.append(answer)  # Delivered on the callback's executor once the caller returns.
        else:
            answer()
        return None
    if owner==CALLBACK and name=='<init>':
        return None
    return NotImplemented
