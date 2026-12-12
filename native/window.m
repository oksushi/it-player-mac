#import <AppKit/AppKit.h>
#import <QuartzCore/CADisplayLink.h>

extern bool tracker_tick(void *, double);
extern void tracker_key(void *, uint16_t, uint8_t, bool);
extern void tracker_click(void *, unsigned, unsigned, bool);
extern void tracker_open(void *, const char *);
extern const uint32_t *tracker_pixels(void *);

@interface TrackerView : NSView <NSDraggingDestination>
@property (nonatomic) void *tracker;
@end

@implementation TrackerView
- (BOOL)acceptsFirstResponder { return YES; }
- (NSRect)displayArea {
    NSSize size = self.bounds.size;
    CGFloat scale = MIN(size.width/640., size.height/400.);
    return NSMakeRect((size.width-640*scale)/2, (size.height-400*scale)/2, 640*scale, 400*scale);
}
- (void)drawRect:(NSRect)dirty {
    [NSColor.blackColor setFill];
    NSRectFill(dirty);
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGDataProviderRef data = CGDataProviderCreateWithData(NULL, tracker_pixels(self.tracker), 640*400*4, NULL);
    CGImageRef image = CGImageCreate(640,400,8,32,640*4,rgb,kCGBitmapByteOrder32Little|kCGImageAlphaNoneSkipFirst,
                                     data,NULL,false,kCGRenderingIntentDefault);
    CGContextSetInterpolationQuality(ctx, kCGInterpolationNone);
    CGContextDrawImage(ctx, self.displayArea, image);
    CGImageRelease(image);
    CGDataProviderRelease(data);
    CGColorSpaceRelease(rgb);
}
- (void)keyDown:(NSEvent *)event {
    NSString *chars = event.charactersIgnoringModifiers;
    unichar c = chars.length ? [chars characterAtIndex:0] : 0;
    if (event.isARepeat && (event.keyCode == 96 || c == ' ' || c == 'm' || c == 's')) return;
    tracker_key(self.tracker,event.keyCode,c < 128 ? c : 0,(event.modifierFlags & NSEventModifierFlagOption) != 0);
}
- (void)mouseDown:(NSEvent *)event {
    NSRect r = self.displayArea;
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    if (NSPointInRect(p,r)) {
        unsigned x = (p.x-r.origin.x)*80/r.size.width;
        unsigned y = (p.y-r.origin.y)*50/r.size.height;
        if (x<80 && y<50) tracker_click(self.tracker,x,49-y,event.clickCount==2);
    }
}
- (void)scrollWheel:(NSEvent *)event {
    if (fabs(event.scrollingDeltaY) >= 1)
        tracker_key(self.tracker,event.scrollingDeltaY>0 ? 126 : 125,0,false);
}
- (NSDragOperation)draggingEntered:(id<NSDraggingInfo>)sender {return NSDragOperationCopy;}
- (BOOL)performDragOperation:(id<NSDraggingInfo>)sender {
    NSURL *url = [[sender.draggingPasteboard readObjectsForClasses:@[NSURL.class]
                         options:@{NSPasteboardURLReadingFileURLsOnlyKey:@YES}] firstObject];
    if (!url.fileSystemRepresentation) return NO;
    tracker_open(self.tracker,url.fileSystemRepresentation);
    return YES;
}
@end

@interface TrackerDelegate : NSObject <NSApplicationDelegate>
@property (strong) NSWindow *window;
@property (strong) TrackerView *view;
@end

@implementation TrackerDelegate
- (void)applicationDidFinishLaunching:(NSNotification *)note {
    NSMenu *menu = [NSMenu new];
    NSMenuItem *appItem = [menu addItemWithTitle:@"" action:nil keyEquivalent:@""];
    NSMenu *app = [[NSMenu alloc] initWithTitle:@"IT Player for Mac"];
    appItem.submenu = app;
    [app addItemWithTitle:@"Hide IT Player for Mac" action:@selector(hide:) keyEquivalent:@"h"];
    [app addItemWithTitle:@"Quit IT Player for Mac" action:@selector(terminate:) keyEquivalent:@"q"];
    NSMenuItem *file = [menu addItemWithTitle:@"" action:nil keyEquivalent:@""];
    file.submenu = [[NSMenu alloc] initWithTitle:@"File"];
    [file.submenu addItemWithTitle:@"Open Module…" action:@selector(openModule:) keyEquivalent:@"o"].target = self;
    [file.submenu addItemWithTitle:@"Close Window" action:@selector(performClose:) keyEquivalent:@"w"];
    NSMenuItem *play = [menu addItemWithTitle:@"" action:nil keyEquivalent:@""];
    play.submenu = [[NSMenu alloc] initWithTitle:@"Playback"];
    NSArray *labels = @[@"Load Module  (F9)",@"Play Song  (F5)",@"Stop  (F8)",@"Mute Channel  (M)",@"Solo Channel  (S)",@"Keyboard Help  (F1)"];
    int keys[] = {101,96,100,101,109,122};
    for (NSUInteger i=0;i<labels.count;i++) {
        NSMenuItem *item = [play.submenu addItemWithTitle:labels[i] action:@selector(transport:) keyEquivalent:@""];
        item.tag = keys[i] + ((i==3 || i==4) ? 256 : 0);
        item.target = self;
    }
    NSApp.mainMenu=menu;
    NSSize available = NSScreen.mainScreen.visibleFrame.size;
    CGFloat factor = MIN(2., MIN((available.width-40)/640., (available.height-65)/400.));
    NSRect rect = NSMakeRect(0,0,640*factor,400*factor);
    self.window = [[NSWindow alloc] initWithContentRect:rect
         styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskMiniaturizable|NSWindowStyleMaskResizable
         backing:NSBackingStoreBuffered defer:NO];
    self.window.title=@"IT Player for Mac";
    self.window.releasedWhenClosed=NO;
    self.window.contentMinSize=NSMakeSize(640,400);
    self.window.contentAspectRatio=NSMakeSize(640,400);
    self.window.contentView=self.view;
    [self.view registerForDraggedTypes:@[NSPasteboardTypeFileURL]];
    [self.window center];
    [self.window makeFirstResponder:self.view];
    [self.window makeKeyAndOrderFront:nil];
    [NSApp activateIgnoringOtherApps:YES];
    if (@available(macOS 14.0, *)) {
        CADisplayLink *link = [self.view displayLinkWithTarget:self selector:@selector(displayFrame:)];
        [link addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
    } else {
        NSTimer *timer = [NSTimer timerWithTimeInterval:1./60 repeats:YES block:^(NSTimer *__unused timer) {
            if (tracker_tick(self.view.tracker, NSProcessInfo.processInfo.systemUptime))
                self.view.needsDisplay=YES;
        }];
        [NSRunLoop.mainRunLoop addTimer:timer forMode:NSRunLoopCommonModes];
    }
}
- (void)displayFrame:(CADisplayLink *)sender API_AVAILABLE(macos(14.0)) {
    if (tracker_tick(self.view.tracker, sender.targetTimestamp)) self.view.needsDisplay=YES;
}
- (void)transport:(NSMenuItem *)item {
    tracker_key(self.view.tracker,item.tag & 255,0,item.tag>255);
}
- (void)openModule:(id)sender {
    NSOpenPanel *panel = NSOpenPanel.openPanel;
    panel.canChooseDirectories=YES;
    [panel beginSheetModalForWindow:self.window completionHandler:^(NSModalResponse result) {
        if (result==NSModalResponseOK && panel.URL.fileSystemRepresentation)
            tracker_open(self.view.tracker,panel.URL.fileSystemRepresentation);
    }];
}
- (BOOL)application:(NSApplication *)sender openFile:(NSString *)file {
    tracker_open(self.view.tracker,file.fileSystemRepresentation);
    return YES;
}
- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)sender {return YES;}
@end

void run_window(void *tracker) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        TrackerDelegate *delegate=[TrackerDelegate new];
        delegate.view=[[TrackerView alloc] initWithFrame:NSMakeRect(0,0,640,400)];
        delegate.view.tracker=tracker;
        NSApp.delegate=delegate;
        [NSApp run];
        NSApp.delegate=nil;
    }
}
