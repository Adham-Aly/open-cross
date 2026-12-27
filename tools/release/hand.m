// Loaded into a test copy of the app only. It reads the AppKit windows and presses their buttons from inside, so that a test
// needs no pointer, no permission and no place on the screen, and nothing about it is part of the app.
//
// In $OC_HAND: `windows.json` says what is open now; a file `press` with the title of a button or menu item is carried out and removed.
#import <AppKit/AppKit.h>
#import <objc/message.h>
#import <objc/runtime.h>

static NSString *folder;

static void nothing(id self, SEL _cmd, ...) {}
static BOOL yes(id self, SEL _cmd) { return YES; }

static void (*showWindow)(id, SEL, NSWindowOrderingMode, NSInteger);
static void showUnseen(NSWindow *self, SEL _cmd, NSWindowOrderingMode place, NSInteger other) {
    self.alphaValue = 0;
    self.ignoresMouseEvents = YES;
    showWindow(self, _cmd, place, other);
}

static NSArray<NSView *> *views(NSView *view) {
    NSMutableArray *all = [NSMutableArray arrayWithObject:view];
    for (NSView *part in view.subviews) if (!part.hidden) [all addObjectsFromArray:views(part)];
    return all;
}

static NSArray<NSWindow *> *windows(void) {
    return [NSApp.windows filteredArrayUsingPredicate:[NSPredicate predicateWithBlock:^BOOL(NSWindow *w, id _) { return w.visible && w.contentView; }]];
}

static NSString *words(id element, SEL attribute) {
    id value = [element respondsToSelector:attribute] ? ((id (*)(id, SEL))objc_msgSend)(element, attribute) : nil;
    if ([value isKindOfClass:NSAttributedString.class]) value = [value string];
    return [value isKindOfClass:NSString.class] && [value length] ? value : nil;
}

// SwiftUI's texts and buttons are no views. They are found as VoiceOver finds them.
// `seen` keeps them alive: some are made anew for each question, and two could get the same address.
static void listDrawn(id element, NSHashTable *seen, NSMutableArray *texts, NSMutableArray *buttons) {
    if ([seen containsObject:element]) return;
    [seen addObject:element];
    NSString *role = words(element, @selector(accessibilityRole));
    NSString *said = words(element, @selector(accessibilityLabel)) ?: words(element, @selector(accessibilityTitle));
    BOOL isText = [role isEqual:NSAccessibilityStaticTextRole] || [role isEqual:@"AXHeading"];
    if (isText) said = words(element, @selector(accessibilityValue)) ?: said;
    NSMutableArray *list = isText ? texts
        : [role isEqual:NSAccessibilityButtonRole] && [element isAccessibilityEnabled] ? buttons : nil;
    if (said && ![list containsObject:said]) [list addObject:said];
    if ([element respondsToSelector:@selector(accessibilityChildren)])
        for (id child in [element accessibilityChildren]) listDrawn(child, seen, texts, buttons);
}

static NSDictionary *described(NSWindow *window) {
    NSMutableArray *texts = [NSMutableArray array], *buttons = [NSMutableArray array];
    for (NSView *view in views(window.contentView)) {
        NSString *text = [view isKindOfClass:NSTextField.class] ? [(NSTextField *)view stringValue]
            : [view isKindOfClass:NSTextView.class] ? [(NSTextView *)view string] : nil;
        if (text.length) [texts addObject:text];
        if ([view isKindOfClass:NSButton.class] && [(NSButton *)view title].length && [(NSButton *)view isEnabled]) [buttons addObject:[(NSButton *)view title]];
    }
    // Only the window of the update is read this way: the library has thousands of parts.
    if ([window.title isEqual:@"Software Update"])
        listDrawn(window.contentView, [NSHashTable hashTableWithOptions:NSPointerFunctionsStrongMemory | NSPointerFunctionsObjectPointerPersonality], texts, buttons);
    return @{@"title": window.title ?: @"", @"texts": texts, @"buttons": buttons};
}

static NSMenuItem *item(NSMenu *menu, NSString *title) {
    // SwiftUI brings a menu up to date only when it opens.
    if ([menu.delegate respondsToSelector:@selector(menuNeedsUpdate:)]) [menu.delegate menuNeedsUpdate:menu];
    if ([menu.delegate respondsToSelector:@selector(menuWillOpen:)]) [menu.delegate menuWillOpen:menu];
    [menu update];
    for (NSMenuItem *one in menu.itemArray) {
        if ([one.title isEqual:title] && one.enabled && !one.hasSubmenu) return one;
        NSMenuItem *found = one.submenu ? item(one.submenu, title) : nil;
        if (found) return found;
    }
    return nil;
}

static BOOL pressDrawn(id element, NSString *title, NSMutableSet *seen, NSMutableArray *labels) {
    NSValue *known = [NSValue valueWithNonretainedObject:element];
    if ([seen containsObject:known]) return NO;
    [seen addObject:known];
    if ([element respondsToSelector:@selector(accessibilityRole)] && [[element accessibilityRole] isEqual:NSAccessibilityButtonRole]) {
        NSString *label = [element respondsToSelector:@selector(accessibilityLabel)] ? [element accessibilityLabel] : nil;
        if (!label.length && [element respondsToSelector:@selector(accessibilityTitle)]) label = [element accessibilityTitle];
        if (label.length) [labels addObject:label];
        if ([label isEqual:title] && [element isAccessibilityEnabled]) return [element accessibilityPerformPress];
    }
    if (![element respondsToSelector:@selector(accessibilityChildren)]) return NO;
    for (id child in [element accessibilityChildren]) if (pressDrawn(child, title, seen, labels)) return YES;
    return NO;
}

static NSArray *offered(NSMenu *menu) {
    NSMutableArray *all = [NSMutableArray array];
    for (NSMenuItem *one in menu.itemArray) {
        if (one.submenu) [all addObjectsFromArray:offered(one.submenu)];
        else if (one.title.length) [all addObject:[one.title stringByAppendingString:one.enabled ? @"" : @" (off)"]];
    }
    return all;
}

static BOOL press(NSString *title, NSMutableArray *labels) {
    if ([title isEqual:@"quit the app"]) { [NSApp terminate:nil]; return YES; }
    for (NSWindow *window in windows())
        for (NSView *view in views(window.contentView))
            if ([view isKindOfClass:NSButton.class] && [[(NSButton *)view title] isEqual:title] && [(NSButton *)view isEnabled]) {
                NSBitmapImageRep *picture = [window.contentView bitmapImageRepForCachingDisplayInRect:window.contentView.bounds];
                [window.contentView cacheDisplayInRect:window.contentView.bounds toBitmapImageRep:picture];
                [[picture representationUsingType:NSBitmapImageFileTypePNG properties:@{}]
                    writeToFile:[folder stringByAppendingPathComponent:[title stringByAppendingString:@".png"]] atomically:YES];
                // Not performClick: that needs a window on the screen, and a modal answer ends this very call.
                [(NSButton *)view sendAction:[(NSButton *)view action] to:[(NSButton *)view target]];
                return YES;
            }
    NSMenuItem *found = item(NSApp.mainMenu, title);
    if (found) {
        [found.menu performActionForItemAtIndex:[found.menu indexOfItem:found]];
        return YES;
    }
    for (NSWindow *window in windows())
        if (pressDrawn(window.contentView, title, [NSMutableSet set], labels)) return YES;
    return NO;
}

static void look(void) {
    NSMutableArray *open = [NSMutableArray array];
    for (NSWindow *window in windows()) [open addObject:described(window)];
    NSData *json = [NSJSONSerialization dataWithJSONObject:@{@"pid": @(getpid()), @"windows": open} options:0 error:nil];
    // `atomically` would wait for the disk each time, and on a busy Mac the app would do nothing else.
    NSString *file = [folder stringByAppendingPathComponent:@"windows.json"], *next = [file stringByAppendingString:@".new"];
    [json writeToFile:next atomically:NO];
    rename(next.fileSystemRepresentation, file.fileSystemRepresentation);
    NSString *order = [folder stringByAppendingPathComponent:@"press"];
    NSString *title = [NSString stringWithContentsOfFile:order encoding:NSUTF8StringEncoding error:nil];
    if (!title) return;
    [NSFileManager.defaultManager removeItemAtPath:order error:nil];
    // In a turn of its own: what is pressed may open an alert, and that one has to be looked at as well.
    [NSRunLoop.mainRunLoop addTimer:[NSTimer timerWithTimeInterval:0 repeats:NO block:^(NSTimer *_) {
        NSMutableArray *labels = [NSMutableArray array];
        if (!press(title, labels)) [[[labels arrayByAddingObjectsFromArray:offered(NSApp.mainMenu)] componentsJoinedByString:@", "] writeToFile:[folder stringByAppendingPathComponent:@"not found"] atomically:YES encoding:NSUTF8StringEncoding error:nil];
    }] forMode:NSRunLoopCommonModes];
}

__attribute__((constructor)) static void begin(void) {
    const char *path = getenv("OC_HAND");
    // The environment is handed on to other programs, which are none of its business.
    unsetenv("DYLD_INSERT_LIBRARIES");
    if (!path || ![NSBundle.mainBundle.bundleIdentifier hasSuffix:@".update-test"]) return;
    folder = @(path);
    // The person at this Mac keeps the front and sees none of it. The app believes that it is in front, as when somebody opens it.
    for (NSString *name in @[@"activateIgnoringOtherApps:", @"activate", @"requestUserAttention:"])
        method_setImplementation(class_getInstanceMethod(NSApplication.class, NSSelectorFromString(name)), (IMP)nothing);
    method_setImplementation(class_getInstanceMethod(NSApplication.class, @selector(isActive)), (IMP)yes);
    showWindow = (void *)method_setImplementation(class_getInstanceMethod(NSWindow.class, @selector(orderWindow:relativeTo:)), (IMP)showUnseen);
    // SwiftUI describes its buttons only when it believes that something like VoiceOver is listening.
    [NSNotificationCenter.defaultCenter addObserverForName:NSApplicationDidFinishLaunchingNotification object:nil queue:nil usingBlock:^(NSNotification *_) {
        ((void (*)(id, SEL, id, id))objc_msgSend)(NSApp, NSSelectorFromString(@"accessibilitySetValue:forAttribute:"), @YES, @"AXEnhancedUserInterface");
    }];
    // In the modes of a modal alert as well.
    [NSRunLoop.mainRunLoop addTimer:[NSTimer timerWithTimeInterval:0.2 repeats:YES block:^(NSTimer *_) { look(); }] forMode:NSRunLoopCommonModes];
}
