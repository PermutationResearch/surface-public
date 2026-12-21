"""Compile phone binaries as data and exercise their guest callbacks in Surface.

Run on a Mac with Xcode's iPhoneOS SDK. No simulator, signing or guest execution
outside the Surface interpreter. All compiled artifacts live in a temporary folder.
"""
from io import BytesIO
from pathlib import Path
import plistlib
import subprocess
import sys
import os
import tempfile
import unittest
from zipfile import ZipFile

sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from surface_app.builds import open_native


SWIFT = r'''import SwiftUI
@main struct PlaygroundApp: App {
    var body: some Scene { WindowGroup { CounterView() } }
}
struct CounterView: View {
    @State private var score = 300
    @State private var enabled = true
    @State private var status = "Pending"
    var body: some View {
        VStack {
            Text(status)
            Text("Votes: \(score)")
            Text(enabled ? "Ready" : "Locked")
            Button("Vote") { if enabled { score += 1 } }
            Button("Lock") { enabled.toggle() }
            Button("Reset") { score = 0; status = "All votes cleared" }
        }
    }
}
'''

BOARD = r'''#import <UIKit/UIKit.h>
@interface BoardController : UIViewController
@property(nonatomic,strong) IBOutlet UILabel *status;
@end
@implementation BoardController
- (void)viewDidLoad { [super viewDidLoad]; }
- (IBAction)apply:(id)sender { self.status.text = @"Applied"; }
@end
int main(int argc, char **argv) { return UIApplicationMain(argc,argv,nil,nil); }
'''

STORYBOARD = r'''<?xml version="1.0" encoding="UTF-8"?>
<document type="com.apple.InterfaceBuilder3.CocoaTouch.Storyboard.XIB" version="3.0" toolsVersion="21762" targetRuntime="iOS.CocoaTouch" propertyAccessControl="none" useAutolayout="YES" useTraitCollections="YES" useSafeAreas="YES" colorMatched="YES" initialViewController="vc1">
<device id="retina6_12" orientation="portrait" appearance="light"/>
<dependencies>
<deployment identifier="iOS"/>
<plugIn identifier="com.apple.InterfaceBuilder.IBCocoaTouchPlugin" version="21754"/>
</dependencies>
<scenes><scene sceneID="sc1"><objects>
<viewController id="vc1" customClass="BoardController" sceneMemberID="viewController">
<view key="view" contentMode="scaleToFill" id="vw1">
<rect key="frame" x="0.0" y="0.0" width="390" height="844"/>
<subviews>
<label opaque="NO" text="Board status" id="lb1">
<rect key="frame" x="20" y="50" width="200" height="44"/>
</label>
<button buttonType="system" id="bt1">
<rect key="frame" x="20" y="130" width="200" height="44"/>
<state key="normal" title="Apply"/>
<connections><action selector="apply:" destination="vc1" eventType="touchUpInside" id="act"/></connections>
</button>
</subviews>
</view>
<connections><outlet property="status" destination="lb1" id="out"/></connections>
</viewController>
<placeholder placeholderIdentifier="IBFirstResponder" id="fr1" sceneMemberID="firstResponder"/>
</objects></scene></scenes></document>
'''

ACTION = r'''#import <UIKit/UIKit.h>
@interface ActionController : UIViewController
@end
@implementation ActionController
-(void)viewDidLoad {
    [super viewDidLoad];
    UILabel *output = [[UILabel alloc] init];
    output.text = @"Idle";
    UIAction *action = [UIAction actionWithTitle:@"Save" image:nil identifier:nil handler:^(UIAction *action) {
        output.text = action.title;
    }];
    UIButton *submit = [UIButton buttonWithType:UIButtonTypeSystem primaryAction:action];
    [self.view addSubview:output];
    [self.view addSubview:submit];
}
@end
int main(int argc, char **argv) { return UIApplicationMain(argc,argv,nil,nil); }
'''


@unittest.skipUnless(sys.platform=='darwin','requires the iPhoneOS SDK')
class Compatibility(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path = Path(directory.name)

    def compile(self,source,*,swift=False,storyboard=False):
        binary = self.path/'Fixture'
        name = 'Fixture.swift' if swift else 'Fixture.m'
        (self.path/name).write_text(source)
        options = (['swiftc','-O','-parse-as-library','-module-cache-path',str(self.path/'Cache')]
                   if swift else ['clang','-O2','-fobjc-arc','-framework','Foundation','-framework','UIKit'])
        subprocess.run(['xcrun','--sdk','iphoneos',*options,'-target','arm64-apple-ios17.0',name,
                        '-o',binary],cwd=self.path,check=True)
        payload = BytesIO()
        prefix = 'Payload/Fixture.app/'
        info = {'CFBundleExecutable':'Fixture'}
        with ZipFile(payload,'w') as archive:
            archive.write(binary,prefix+'Fixture')
            if storyboard:
                info['UIMainStoryboardFile'] = 'Main'
                (self.path/'Main.storyboard').write_text(STORYBOARD)
                cache = os.getenv('SURFACE_STORYBOARD_FIXTURE')
                if cache:
                    compiled = Path(cache)
                    self.assertEqual(compiled.with_suffix('.storyboard').read_text(),STORYBOARD,
                                     'Compiled storyboard fixture has a different source')
                else:
                    subprocess.run(['xcrun','ibtool','--compile','Main.storyboardc','Main.storyboard',
                                    '--target-device','iphone','--minimum-deployment-target','17.0'],
                                   cwd=self.path,check=True)
                    compiled = self.path/'Main.storyboardc'
                for file in compiled.iterdir():
                    archive.write(file,prefix+'Base.lproj/Main.storyboardc/'+file.name)
            archive.writestr(prefix+'Info.plist',plistlib.dumps(info))
        self.sim = open_native(payload.getvalue())

    def labels(self):
        return [node['label'] for node in self.sim.nodes if node['role']=='Text']

    def tap(self,title):
        self.sim.step(dict(type='tap',query=dict(label=title)))

    def test_swiftui_state_survives_rebuild_and_controls_branches(self):
        self.compile(SWIFT,swift=True)
        self.assertIn('Votes: 300',self.labels())
        self.tap('Vote')
        self.assertIn('Votes: 301',self.labels())
        self.tap('Lock')
        self.assertIn('Locked',self.labels())
        self.tap('Vote')
        self.assertIn('Votes: 301',self.labels())
        self.tap('Reset')
        self.assertIn('Votes: 0',self.labels())
        self.assertIn('All votes cleared',self.labels())

    def test_storyboard_loads_entry_and_connects_custom_outlet(self):
        self.compile(BOARD,storyboard=True)
        self.assertIn('Board status',self.labels())
        self.tap('Apply')
        self.assertIn('Applied',self.labels())

    def test_primary_action_delivers_captured_label(self):
        self.compile(ACTION)
        self.assertIn('Idle',self.labels())
        self.tap('Save')
        self.assertIn('Save',self.labels())


if __name__=='__main__':
    unittest.main()
