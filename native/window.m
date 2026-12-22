#import <AppKit/AppKit.h>
#import <QuartzCore/CADisplayLink.h>

extern bool tracker_tick(void *, double);
extern void tracker_key(void *, uint16_t, uint8_t, uint8_t, bool);
extern void tracker_key_up(void *, uint16_t);
extern void tracker_click(void *, unsigned, unsigned, bool);
extern void tracker_drag(void *, unsigned, unsigned);
extern void tracker_command(void *, int);
extern void tracker_open(void *, const char *);
extern bool tracker_modified(void *);
extern int tracker_request(void *, char *, size_t);
extern bool tracker_folder(void *, char *, size_t);
extern void tracker_chosen(void *, int, const char *);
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
    NSEventModifierFlags f = event.modifierFlags;
    uint8_t mods = (f & NSEventModifierFlagShift ? 1 : 0) | (f & NSEventModifierFlagControl ? 2 : 0) |
                   (f & NSEventModifierFlagOption ? 4 : 0) | (f & NSEventModifierFlagCommand ? 8 : 0);
    // Function keys only act once, however long they are held.
    if (event.isARepeat && c >= NSF1FunctionKey && c <= NSF35FunctionKey) return;
    tracker_key(self.tracker,event.keyCode,c < 127 ? c : 0,mods,event.isARepeat);
}
- (void)keyUp:(NSEvent *)event { tracker_key_up(self.tracker,event.keyCode); }
- (bool)place:(NSEvent *)event x:(unsigned *)x y:(unsigned *)y {
    NSRect r = self.displayArea;
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    if (!NSPointInRect(p,r)) return false;
    *x = MIN(639,(p.x-r.origin.x)*640/r.size.width);
    *y = 399-MIN(399,(p.y-r.origin.y)*400/r.size.height);
    return true;
}
- (void)mouseDown:(NSEvent *)event {
    unsigned x, y;
    if ([self place:event x:&x y:&y]) tracker_click(self.tracker,x,y,event.clickCount==2);
}
- (void)mouseDragged:(NSEvent *)event {
    unsigned x, y;
    if ([self place:event x:&x y:&y]) tracker_drag(self.tracker,x,y);
}
- (void)scrollWheel:(NSEvent *)event {
    if (fabs(event.scrollingDeltaY) >= 1)
        tracker_key(self.tracker,event.scrollingDeltaY>0 ? 126 : 125,0,0,false);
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

@interface TrackerDelegate : NSObject <NSApplicationDelegate, NSWindowDelegate>
@property (nonatomic) bool asking;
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
    NSMenu *(^submenu)(NSString *) = ^(NSString *title) {
        NSMenuItem *item = [menu addItemWithTitle:@"" action:nil keyEquivalent:@""];
        return item.submenu = [[NSMenu alloc] initWithTitle:title];
    };
    // The numbers are the command values in app.rs.
    void (^add)(NSMenu *, NSString *, int, NSString *) = ^(NSMenu *m, NSString *title, int tag, NSString *key) {
        NSMenuItem *item = [m addItemWithTitle:title action:@selector(command:) keyEquivalent:key];
        item.tag = tag;
        item.target = self;
    };
    NSMenuItem *gap = NSMenuItem.separatorItem;
    add(file.submenu,@"New Song",1,@"n");
    [file.submenu addItemWithTitle:@"Open…" action:@selector(openModule:) keyEquivalent:@"o"].target = self;
    [file.submenu addItem:gap];
    add(file.submenu,@"Save",2,@"s");
    add(file.submenu,@"Save As…",3,@"S");
    [file.submenu addItem:gap.copy];
    add(file.submenu,@"Export for Ableton Live…",4,@"e");
    add(file.submenu,@"Export WAV…",5,@"E");
    [file.submenu addItem:gap.copy];
    [file.submenu addItemWithTitle:@"Close Window" action:@selector(performClose:) keyEquivalent:@"w"];
    NSMenu *edit = submenu(@"Edit");
    add(edit,@"Undo",6,@"z");
    add(edit,@"Redo",7,@"Z");
    [edit addItem:gap.copy];
    add(edit,@"Cut Block",8,@"x");
    add(edit,@"Copy Block",9,@"c");
    add(edit,@"Paste Block",10,@"v");
    add(edit,@"Mark Whole Pattern",11,@"a");
    NSMenu *view = submenu(@"View");
    NSArray *views = @[@"Playing  (F5)",@"Pattern  (F2)",@"Samples  (F3)",@"Instruments  (F4)",
                       @"Orders and Channels  (F11)",@"Song Variables  (F12)",@"Message  (⇧F9)",
                       @"MIDI and Ableton Live  (⇧F1)"];
    for (NSUInteger i=0;i<views.count;i++)
        add(view,views[i],20+(int)i,[NSString stringWithFormat:@"%lu",(unsigned long)i+1]);
    NSMenu *play = submenu(@"Playback");
    add(play,@"Play Song  (F5)",105,@"");
    add(play,@"Play Pattern  (F6)",106,@"");
    add(play,@"Play from Cursor  (F7)",107,@"");
    add(play,@"Stop  (F8)",108,@"");
    [play addItem:gap.copy];
    add(play,@"Radio  (R)",14,@"r");
    [play addItem:gap.copy];
    add(play,@"Mute Channel  (⌥F9)",12,@"");
    add(play,@"Solo Channel  (⌥F10)",13,@"");
    [play addItem:gap.copy];
    add(play,@"Load Module  (F9)",109,@"");
    add(play,@"Keyboard Help  (F1)",101,@"");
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
    self.window.delegate=self;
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
            [self advance:NSProcessInfo.processInfo.systemUptime];
        }];
        [NSRunLoop.mainRunLoop addTimer:timer forMode:NSRunLoopCommonModes];
    }
}
- (void)displayFrame:(CADisplayLink *)sender API_AVAILABLE(macos(14.0)) {
    [self advance:sender.targetTimestamp];
}
- (void)advance:(double)time {
    if (tracker_tick(self.view.tracker,time)) {
        self.view.needsDisplay=YES;
        self.window.documentEdited=tracker_modified(self.view.tracker);
    }
    if (self.asking) return;
    char text[4096];
    int request = tracker_request(self.view.tracker,text,sizeof text);
    if (request) [self ask:request name:[NSString stringWithUTF8String:text] ?: @""];
}
// The numbers are from Request::code in app.rs.
- (void)ask:(int)request name:(NSString *)name {
    if (request==6) {
        [NSWorkspace.sharedWorkspace activateFileViewerSelectingURLs:@[[NSURL fileURLWithPath:name]]];
        return;
    }
    NSSavePanel *panel;
    if (request==2) {
        NSOpenPanel *open = NSOpenPanel.openPanel;
        open.canChooseFiles=NO;
        open.canChooseDirectories=YES;
        open.canCreateDirectories=YES;
        open.prompt=@"Export Here";
        open.message=@"Choose where to put the new folder for Ableton Live.";
        panel=open;
    } else {
        panel=NSSavePanel.savePanel;
        panel.nameFieldStringValue=name;
    }
    char folder[4096];
    if (request<=3 && tracker_folder(self.view.tracker,folder,sizeof folder))
        panel.directoryURL=[NSURL fileURLWithFileSystemRepresentation:folder isDirectory:YES relativeToURL:nil];
    self.asking=true;
    [panel beginSheetModalForWindow:self.window completionHandler:^(NSModalResponse result) {
        self.asking=false;
        if (result==NSModalResponseOK && panel.URL.fileSystemRepresentation)
            tracker_chosen(self.view.tracker,request,panel.URL.fileSystemRepresentation);
    }];
}
- (void)command:(NSMenuItem *)item { tracker_command(self.view.tracker,(int)item.tag); }
- (void)windowDidResignKey:(NSNotification *)note { tracker_key_up(self.view.tracker,UINT16_MAX); }
- (BOOL)windowShouldClose:(NSWindow *)sender {
    [NSApp terminate:nil];
    return NO;
}
- (NSApplicationTerminateReply)applicationShouldTerminate:(NSApplication *)sender {
    if (!tracker_modified(self.view.tracker)) return NSTerminateNow;
    NSAlert *alert = [NSAlert new];
    alert.messageText=@"Save the changes to this song?";
    alert.informativeText=@"They will be lost if you don’t save them.";
    [alert addButtonWithTitle:@"Save"];
    [alert addButtonWithTitle:@"Cancel"];
    [alert addButtonWithTitle:@"Don’t Save"].hasDestructiveAction=YES;
    NSModalResponse answer = [alert runModal];
    if (answer==NSAlertThirdButtonReturn) return NSTerminateNow;
    if (answer==NSAlertFirstButtonReturn) {
        tracker_command(self.view.tracker,2);
        if (!tracker_modified(self.view.tracker)) return NSTerminateNow;
        // A new song needs a name first. Its save panel opens next.
    }
    return NSTerminateCancel;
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
