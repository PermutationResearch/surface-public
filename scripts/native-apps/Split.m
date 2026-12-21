#import <UIKit/UIKit.h>

@interface SplitController : UIViewController
@end

@implementation SplitController
static UIStackView *stack;
static UITextField *bill, *party;
static UILabel *total;

- (UITextField *)field:(NSString *)name {
    UILabel *caption = [UILabel new];
    caption.text = name;
    [stack addArrangedSubview:caption];
    UITextField *input = [UITextField new];
    input.borderStyle = UITextBorderStyleRoundedRect;
    input.keyboardType = UIKeyboardTypeNumberPad;
    input.placeholder = name;
    [stack addArrangedSubview:input];
    return input;
}

- (void)choice:(NSString *)title tip:(NSInteger)tip {
    UIButton *action = [UIButton buttonWithType:UIButtonTypeSystem];
    [action setTitle:title forState:UIControlStateNormal];
    action.tag = tip;
    [action addTarget:self action:@selector(split:) forControlEvents:UIControlEventTouchUpInside];
    [stack addArrangedSubview:action];
}

- (void)viewDidLoad {
    [super viewDidLoad];
    self.view.backgroundColor = UIColor.systemBackgroundColor;
    stack = [UIStackView new];
    stack.axis = UILayoutConstraintAxisVertical;
    stack.spacing = 8;
    stack.distribution = UIStackViewDistributionFillEqually;
    stack.frame = CGRectMake(24, 72, 328, 460);
    [self.view addSubview:stack];
    bill = [self field:@"Bill in whole dollars"];
    party = [self field:@"Number of people"];
    [self choice:@"Split with 15% tip" tip:15];
    [self choice:@"Split with 18% tip" tip:18];
    [self choice:@"Split with 20% tip" tip:20];
    total = [UILabel new];
    total.text = @"Choose a tip to split the check";
    [stack addArrangedSubview:total];
    [self choice:@"Clear" tip:100];
}

- (void)split:(UIButton *)sender {
    int tip = (int)sender.tag;
    if (tip == 100) {
        bill.text = @"";
        party.text = @"";
        total.text = @"Choose a tip to split the check";
        return;
    }
    int dollars = bill.text.intValue;
    int people = party.text.intValue;
    if (dollars < 1 || people < 1 || dollars > 999999 || people > 999999) {
        total.text = @"Enter a bill and a party size";
        return;
    }
    int share = (dollars * (100 + tip) + people / 2) / people;
    total.text = [NSString stringWithFormat:@"$%d.%02d per person", share / 100, share % 100];
}
@end

@interface SplitApp : UIResponder <UIApplicationDelegate>
@property(nonatomic, retain) UIWindow *window;
@end
@implementation SplitApp
- (BOOL)application:(UIApplication *)application didFinishLaunchingWithOptions:(NSDictionary *)options {
    self.window = [[UIWindow alloc] initWithFrame:UIScreen.mainScreen.bounds];
    self.window.rootViewController = [SplitController new];
    [self.window makeKeyAndVisible];
    return YES;
}
@end
int main(int argc, char **argv) {
    @autoreleasepool {
        return UIApplicationMain(argc, argv, nil, NSStringFromClass([SplitApp class]));
    }
}
