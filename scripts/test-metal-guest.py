"""Build an independent arm64 iPhone app and check its actual live Metal frames.

Run with SURFACE_METAL=1 on macOS with Xcode's iPhoneOS SDK and ANGLE.
The unsigned guest is interpreted only by Surface. The test uses its own local
temporary allowlist and leaves the user's trust settings unchanged.
"""
from hashlib import sha256
from io import BytesIO
import os
from pathlib import Path
import plistlib
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
from zipfile import ZipFile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from surface_app import builds
from surface_app.pixels import decode


SOURCE = r"""// SPDX-License-Identifier: MIT
#import <UIKit/UIKit.h>
#import <QuartzCore/QuartzCore.h>
#import <OpenGLES/ES1/gl.h>
#import <OpenGLES/ES1/glext.h>

@interface OrbitController : UIViewController {
    EAGLContext *_context;
    unsigned _frame;
}
@end

@implementation OrbitController
- (void)viewDidLoad {
    [super viewDidLoad];
    UILabel *label = [UILabel new];
    label.text = @"Orbit";
    [self.view addSubview:label];

    CAEAGLLayer *layer = [CAEAGLLayer new];
    layer.frame = CGRectMake(0, 0, 64, 64);
    [self.view.layer addSublayer:layer];
    _context = [[EAGLContext alloc] initWithAPI:kEAGLRenderingAPIOpenGLES1];
    [EAGLContext setCurrentContext:_context];
    GLuint target, color;
    glGenFramebuffersOES(1, &target);
    glBindFramebufferOES(GL_FRAMEBUFFER_OES, target);
    glGenRenderbuffersOES(1, &color);
    glBindRenderbufferOES(GL_RENDERBUFFER_OES, color);
    [_context renderbufferStorage:GL_RENDERBUFFER_OES fromDrawable:layer];
    glFramebufferRenderbufferOES(GL_FRAMEBUFFER_OES, GL_COLOR_ATTACHMENT0_OES,
                                 GL_RENDERBUFFER_OES, color);
    glViewport(0, 0, 64, 64);
    glClearColor(0, 0, 1, 1);
    glEnableClientState(GL_VERTEX_ARRAY);
    CADisplayLink *link = [CADisplayLink displayLinkWithTarget:self selector:@selector(draw:)];
    [link addToRunLoop:NSRunLoop.mainRunLoop forMode:NSDefaultRunLoopMode];
}

- (void)draw:(CADisplayLink *)link {
    static const GLfloat left[]  = {-1, -1, 0, -1, -0.5f, 1};
    static const GLfloat right[] = { 0, -1, 1, -1,  0.5f, 1};
    glClear(GL_COLOR_BUFFER_BIT);
    glVertexPointer(2, GL_FLOAT, 0, (_frame & 1) ? right : left);
    glDrawArrays(GL_TRIANGLES, 0, 3);
    [_context presentRenderbuffer:GL_RENDERBUFFER_OES];
    if (++_frame == 4) [link invalidate];
}
@end

@interface OrbitApp : UIResponder <UIApplicationDelegate>
@property(nonatomic, strong) UIWindow *window;
@end

@implementation OrbitApp
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)options {
    self.window = [[UIWindow alloc] initWithFrame:UIScreen.mainScreen.bounds];
    self.window.rootViewController = [OrbitController new];
    [self.window makeKeyAndVisible];
    return YES;
}
@end

int main(int argc, char **argv) {
    @autoreleasepool {
        return UIApplicationMain(argc, argv, nil, NSStringFromClass(OrbitApp.class));
    }
}
"""


def compile_guest(folder):
    (folder/'Orbit.m').write_text(SOURCE)
    subprocess.run(['xcrun','--sdk','iphoneos','clang','-target','arm64-apple-ios17.0',
                    '-O2','-fobjc-arc','-Wno-deprecated-declarations',
                    '-framework','Foundation','-framework','UIKit',
                    '-framework','QuartzCore','-framework','OpenGLES',
                    'Orbit.m','-o','Orbit'],cwd=folder,check=True)
    info = dict(CFBundleExecutable='Orbit',CFBundleIdentifier='local.surface.orbit',
                CFBundleName='Orbit',CFBundlePackageType='APPL',CFBundleVersion='1')
    package = BytesIO()
    with ZipFile(package,'w') as ipa:
        ipa.write(folder/'Orbit','Payload/Orbit.app/Orbit')
        ipa.writestr('Payload/Orbit.app/Info.plist',plistlib.dumps(info))
    return package.getvalue()


@unittest.skipUnless(sys.platform == 'darwin' and os.getenv('SURFACE_METAL') == '1',
                     'requires macOS and opted-in Metal hardware')
class IndependentGuest(unittest.TestCase):
    def test_allowlisted_display_link(self):
        with tempfile.TemporaryDirectory() as temp:
            data = compile_guest(Path(temp))
            trust = Path(temp)/'allowed'
            with patch.dict(os.environ, SURFACE_METAL_ALLOWLIST=str(trust)):
                trust.write_text('')
                self.assertFalse(builds.gpu_allowed(data))
                trust.write_text(sha256(data).hexdigest()+'\n')
                self.assertFalse(builds.gpu_allowed(data+b'changed'))
                with patch.dict(os.environ, SURFACE_METAL='0'):
                    self.assertFalse(builds.gpu_allowed(data))
                sim = builds.open_native(data,live=True)
                program = sim.program
                gpu = program.graphics
                self.assertIsNotNone(gpu)
                self.addCleanup(gpu.close)
                blue,white = bytes.fromhex('0000ffff'),bytes.fromhex('ffffffff')
                for seq in range(1,5):
                    self.assertTrue(gpu.active)
                    index,w,h,image = gpu.tick(program)
                    self.assertEqual((index,w,h),(seq,64,64))
                    pixels = decode(image)
                    offsets = [4*(w*32+x) for x in (16,48)]
                    pair = [pixels[i:i+4] for i in offsets]
                    self.assertEqual(pair,[white,blue] if seq%2 else [blue,white])
                self.assertFalse(gpu.active)
                self.assertEqual(gpu.stats['draws'],4)
                self.assertEqual(gpu.stats['presents'],4)
                self.assertIn('Metal',gpu.stats['renderer'])
                self.assertEqual(gpu.tick(program)[0],4)
                print('Orbit',gpu.stats)


if __name__=='__main__':
    unittest.main()
