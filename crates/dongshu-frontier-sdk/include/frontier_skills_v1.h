#ifndef FRONTIER_SKILLS_V1_H
#define FRONTIER_SKILLS_V1_H
#include <stdint.h>

#define FSK_V1_NAME "dongshu::FrontierSkillsV1"
#define FSK_V1_MAGIC UINT32_C(0x314b5346)
#define FSK_V1_ABI 1

enum FskResult { FSK_OK=0, FSK_INVALID=1, FSK_WRONG_THREAD=2, FSK_NO_HUNTER=3,
    FSK_UNKNOWN_SOURCE=4, FSK_INACTIVE=5, FSK_NEED_CONTEXT=6, FSK_UNSUPPORTED=7, FSK_NO_SPACE=8 };
enum FskFlags { FSK_EQUIPPED=1, FSK_GRANTED=2, FSK_ACTIVE=4, FSK_CONTEXTUAL=8,
    FSK_CAN_TRIGGER=16, FSK_RED_BUFF=32, FSK_BLUE_BUFF=64, FSK_TARGET_STATE=128 };
enum FskTree { FSK_FLASH=210, FSK_DODGE=211, FSK_FLOW=212, FSK_BLOCK=213,
    FSK_BLOOD=214, FSK_THUNDER=215, FSK_RESOLVE=216, FSK_DOMINANCE=217,
    FSK_HUNGER=218, FSK_STATUS_PURSUIT=219, FSK_ASSAULT=220, FSK_BREAKTHROUGH=221,
    FSK_ONSLAUGHT=222, FSK_REFLECTION=223, FSK_ICE_FIELD=224, FSK_OPENING=225,
    FSK_CONSUMPTION=226, FSK_PROVOCATION=227, FSK_CHEER=228, FSK_LION=229 };

typedef struct FskGrant {
    uint32_t tree;
    int32_t level;
    uint32_t frames;
} FskGrant;

typedef struct FskSkillState {
    uint32_t tree, flags;
    int32_t equipped_points, equipped_level, granted_level, effective_level;
    uint32_t rank, progress, remaining_frames, auxiliary_frames, grant_frames;
    int32_t attack, defense, affinity, critical_add_bps, physical_zone, element_zone;
    uint32_t multiplier_bps;
    int32_t parameter, auxiliary;
} FskSkillState;

typedef struct FskApiV1 {
    uint32_t version, size;
    uint32_t (*open_source)(uint32_t *out_source);
    uint32_t (*close_source)(uint32_t source);
    uint32_t (*set_group)(uint32_t source,uint32_t group,const FskGrant *entries,uint32_t count);
    uint32_t (*revoke_group)(uint32_t source,uint32_t group);
    uint32_t (*query)(uint32_t actor,uint32_t tree,uint32_t monster,uint32_t part,FskSkillState *out_state);
    uint32_t (*trigger)(uint32_t source,uint32_t actor,uint32_t tree,uint32_t rank);
} FskApiV1;
#endif
