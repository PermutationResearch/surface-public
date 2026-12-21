#import <UIKit/UIKit.h>
@interface Welcome : UIViewController
@end
@implementation Welcome
- (void)viewDidLoad {
    [super viewDidLoad];
    UILabel *label = [UILabel new];
    label.text = @"Hello from iOS";
    [self.view addSubview:label];
}
@end
int main(int argc, char **argv) {
    return UIApplicationMain(argc, argv, nil, nil);
}
