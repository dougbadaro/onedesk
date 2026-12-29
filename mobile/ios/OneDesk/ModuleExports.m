#import <React/RCTBridgeModule.h>

@interface RCT_EXTERN_MODULE(OneDeskPlatform, NSObject)
RCT_EXTERN_METHOD(saved:(RCTPromiseResolveBlock)resolve reject:(RCTPromiseRejectBlock)reject)
RCT_EXTERN_METHOD(forget:(RCTPromiseResolveBlock)resolve reject:(RCTPromiseRejectBlock)reject)
RCT_EXTERN_METHOD(paste:(RCTPromiseResolveBlock)resolve reject:(RCTPromiseRejectBlock)reject)
RCT_EXTERN_METHOD(open:(NSString *)invite saved:(BOOL)saved
                  resolve:(RCTPromiseResolveBlock)resolve reject:(RCTPromiseRejectBlock)reject)
@end
