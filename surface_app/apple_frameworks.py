"""Guest-only framework objects, simulated device attitude and Core Animation transforms."""
import math

from .arm_memory import HEAP, bits, double, read
from .native import Widget

IDENTITY = tuple(float(i%5==0) for i in range(16))


def matrix(image, addr):
    return tuple(double(read(image,addr+8*i)) for i in range(16))


def write(image, addr, values):
    for i,value in enumerate(values):
        image.memory[addr+i*8] = bits(value)


def vectors(v, *values):
    for i,value in enumerate(values):
        v[i] = (bits(value),0)
    return 0


def initialize(image):
    image.roll = 0.
    image.timer = None
    constants = {'_CATransform3DIdentity':IDENTITY, '_CGPointZero':(0.,0.),
                 '_UIFontWeightRegular':(0.,), '_kCAAlignmentCenter':(0.,)}
    for i,(key,val) in enumerate(list(image.memory.items())):
        if val in constants:
            addr = HEAP+0x10000+256*i
            image.memory[key] = addr
            write(image,addr,constants[val])


def runtime(image, call, r, v):
    obj = r[0]
    if call in ('_objc_retain','_objc_retainAutorelease','_objc_retainAutoreleasedReturnValue',
                '_objc_autoreleaseReturnValue','_objc_unsafeClaimAutoreleasedReturnValue'):
        return obj
    if call=='_objc_release':
        return 0
    if call=='_objc_alloc':
        return Widget(obj)
    if call=='_objc_getProperty':
        return read(image,obj+r[2])
    if call=='_objc_setProperty_atomic':
        image.memory[obj+r[3]] = r[2]
        return 0
    if call=='_objc_copyStruct' and 0<=r[2]<=512:
        for off in range(0,r[2],8):
            image.memory[obj+off] = read(image,r[1]+off)
        return 0
    a,b,c,d = (double(t[0]) for t in v[:4])
    if call=='_CGRectGetMaxY':
        return vectors(v,b+d)
    if call in ('_CATransform3DMakeRotation','_CATransform3DMakeTranslation','_CATransform3DTranslate'):
        t = list(matrix(image,obj) if call=='_CATransform3DTranslate' else IDENTITY)
        if call=='_CATransform3DMakeRotation':
            co,si = math.cos(a),math.sin(a)
            axis = (b,c,d)
            for i in range(3):
                for j in range(3):
                    sign = ((j-i+1)%3)-1
                    t[4*i+j] = co*(i==j)+(1-co)*axis[i]*axis[j]+si*sign*axis[3-i-j if i!=j else 0]
        else:
            for i in range(4):
                t[12+i] += a*t[i]+b*t[i+4]+c*t[i+8]
        write(image,r[8],t)
        return 0
    raise ValueError('Unsupported iOS call '+call)


def message(image, selector, r, v):
    obj = r[0]
    f = [double(t[0]) for t in v[:4]]
    if selector=='safeAreaInsets':
        return vectors(v,0,0,0,0)
    if selector=='font':
        return Widget('UIFont')
    if selector=='lineHeight':
        return vectors(v,14.)
    if selector=='mainScreen':
        return Widget('UIScreen')
    if selector=='scale':
        return vectors(v,2.)
    if selector in ('frame','bounds'):
        frame = obj.fields.get('frame',(0,0,*image.dimensions))
        return vectors(v,*(frame if selector=='frame' else (0,0,*frame[2:])))
    if selector in ('initWithFrame:','setFrame:','setBounds:'):
        obj.fields['frame'] = tuple(f)
        return obj
    if selector=='setPosition:':
        obj.fields['position'] = tuple(f[:2])
    elif selector=='layer':
        if isinstance(obj,str):
            return Widget(obj)
        return obj.fields.setdefault('layer',Widget('CALayer'))
    elif selector in ('setTransform:','setSublayerTransform:'):
        obj.fields[selector] = matrix(image,r[2])
    elif selector=='addSublayer:':
        r[2].fields['parent'] = obj
        obj.children.append(r[2])
    elif selector=='setString:':
        obj.text = image.text(r[2])
    elif selector in ('setCornerRadius:','setBorderWidth:','setFontSize:'):
        obj.fields[selector] = f[0]
    elif selector in ('setDoubleSided:','setBorderColor:','setForegroundColor:','setBackgroundColor:'):
        obj.fields[selector] = r[2]
    elif selector=='CGColor':
        return obj
    elif selector in ('colorWithRed:green:blue:alpha:','colorWithWhite:alpha:'):
        rgb = f[:3] if selector.startswith('colorWithRed') else [f[0]]*3
        return '#'+''.join(f'{round(255*min(1,max(0,c))):02x}' for c in rgb)
    elif selector in ('systemBackgroundColor','secondarySystemBackgroundColor','blackColor','secondaryLabelColor'):
        return {'systemBackgroundColor':'#ffffff','secondarySystemBackgroundColor':'#f2f2f7',
                'blackColor':'#000000','secondaryLabelColor':'#636366'}[selector]
    elif selector=='initWithTarget:action:':
        obj.handler = image.selector(r[3])
        return obj
    elif selector=='addGestureRecognizer:':
        obj.handler = r[2].handler
    elif selector=='scheduledTimerWithTimeInterval:target:selector:userInfo:repeats:':
        if r[2]!=image.controller:
            raise ValueError('Unsupported timer target')
        image.timer = image.selector(r[3])
        return Widget('NSTimer')
    elif selector=='startDeviceMotionUpdatesUsingReferenceFrame:':
        image.motion = True
    elif selector in ('accelerometerData','gyroData','deviceMotion','attitude'):
        return Widget(selector)
    elif selector in ('isAccelerometerAvailable','isGyroAvailable','isDeviceMotionAvailable'):
        return 1
    elif selector=='quaternion':
        return vectors(v,math.sin(image.roll/2),0,0,math.cos(image.roll/2))
    elif selector in ('roll','pitch','yaw','heading'):
        return vectors(v,image.roll if selector=='roll' else 0)
    elif selector in ('acceleration','gravity'):
        return vectors(v,0,-math.sin(image.roll),-math.cos(image.roll))
    elif selector in ('rotationRate','userAcceleration'):
        return vectors(v,0,0,0)
    elif selector=='magneticField':
        write(image,r[8],(0,0,0))
        image.memory[r[8]+24] = -1
    elif selector not in ('setAccelerometerUpdateInterval:','setGyroUpdateInterval:',
            'setDeviceMotionUpdateInterval:','startAccelerometerUpdates','startGyroUpdates',
            'setRootViewController:','makeKeyAndVisible',
            'begin','commit','setDisableActions:','setAlignmentMode:','setContentsScale:',
            'setEdgeAntialiasingMask:','setTextAlignment:','setTextColor:','setNumberOfLines:',
            'setFont:','systemFontOfSize:','monospacedSystemFontOfSize:weight:'):
        raise ValueError('Unsupported UIKit selector '+selector)
    return 0
