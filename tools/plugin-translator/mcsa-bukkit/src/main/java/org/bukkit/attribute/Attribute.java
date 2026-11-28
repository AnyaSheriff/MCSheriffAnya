package org.bukkit.attribute;
public interface Attribute extends org.bukkit.Keyed {
 Attribute ARMOR=new ru.mcsa.bukkit.AttributeValue("armor");
 Attribute ARMOR_TOUGHNESS=new ru.mcsa.bukkit.AttributeValue("armor_toughness");
 Attribute ATTACK_DAMAGE=new ru.mcsa.bukkit.AttributeValue("attack_damage");
 Attribute ATTACK_KNOCKBACK=new ru.mcsa.bukkit.AttributeValue("attack_knockback");
 Attribute ATTACK_SPEED=new ru.mcsa.bukkit.AttributeValue("attack_speed");
 Attribute BLOCK_BREAK_SPEED=new ru.mcsa.bukkit.AttributeValue("block_break_speed");
 Attribute BLOCK_INTERACTION_RANGE=new ru.mcsa.bukkit.AttributeValue("block_interaction_range");
 Attribute BURNING_TIME=new ru.mcsa.bukkit.AttributeValue("burning_time");
 Attribute CAMERA_DISTANCE=new ru.mcsa.bukkit.AttributeValue("camera_distance");
 Attribute EXPLOSION_KNOCKBACK_RESISTANCE=new ru.mcsa.bukkit.AttributeValue("explosion_knockback_resistance");
 Attribute ENTITY_INTERACTION_RANGE=new ru.mcsa.bukkit.AttributeValue("entity_interaction_range");
 Attribute FALL_DAMAGE_MULTIPLIER=new ru.mcsa.bukkit.AttributeValue("fall_damage_multiplier");
 Attribute FLYING_SPEED=new ru.mcsa.bukkit.AttributeValue("flying_speed");
 Attribute FOLLOW_RANGE=new ru.mcsa.bukkit.AttributeValue("follow_range");
 Attribute GRAVITY=new ru.mcsa.bukkit.AttributeValue("gravity");
 Attribute JUMP_STRENGTH=new ru.mcsa.bukkit.AttributeValue("jump_strength");
 Attribute KNOCKBACK_RESISTANCE=new ru.mcsa.bukkit.AttributeValue("knockback_resistance");
 Attribute LUCK=new ru.mcsa.bukkit.AttributeValue("luck");
 Attribute MAX_ABSORPTION=new ru.mcsa.bukkit.AttributeValue("max_absorption");
 Attribute MAX_HEALTH=new ru.mcsa.bukkit.AttributeValue("max_health");
 Attribute MINING_EFFICIENCY=new ru.mcsa.bukkit.AttributeValue("mining_efficiency");
 Attribute MOVEMENT_EFFICIENCY=new ru.mcsa.bukkit.AttributeValue("movement_efficiency");
 Attribute MOVEMENT_SPEED=new ru.mcsa.bukkit.AttributeValue("movement_speed");
 Attribute OXYGEN_BONUS=new ru.mcsa.bukkit.AttributeValue("oxygen_bonus");
 Attribute SAFE_FALL_DISTANCE=new ru.mcsa.bukkit.AttributeValue("safe_fall_distance");
 Attribute SCALE=new ru.mcsa.bukkit.AttributeValue("scale");
 Attribute SNEAKING_SPEED=new ru.mcsa.bukkit.AttributeValue("sneaking_speed");
 Attribute SPAWN_REINFORCEMENTS=new ru.mcsa.bukkit.AttributeValue("spawn_reinforcements");
 Attribute STEP_HEIGHT=new ru.mcsa.bukkit.AttributeValue("step_height");
 Attribute SUBMERGED_MINING_SPEED=new ru.mcsa.bukkit.AttributeValue("submerged_mining_speed");
 Attribute SWEEPING_DAMAGE_RATIO=new ru.mcsa.bukkit.AttributeValue("sweeping_damage_ratio");
 Attribute TEMPT_RANGE=new ru.mcsa.bukkit.AttributeValue("tempt_range");
 Attribute WATER_MOVEMENT_EFFICIENCY=new ru.mcsa.bukkit.AttributeValue("water_movement_efficiency");
 Attribute WAYPOINT_TRANSMIT_RANGE=new ru.mcsa.bukkit.AttributeValue("waypoint_transmit_range");
 Attribute WAYPOINT_RECEIVE_RANGE=new ru.mcsa.bukkit.AttributeValue("waypoint_receive_range");
 // Имена полей в Bukkit 1.21.1. Ключи атрибутов берём из текущего реестра.
 // https://jd.papermc.io/paper/1.21.1/org/bukkit/attribute/Attribute.html
 @Deprecated Attribute GENERIC_MAX_HEALTH=MAX_HEALTH;
 @Deprecated Attribute GENERIC_SCALE=SCALE;
 @Deprecated Attribute PLAYER_BLOCK_INTERACTION_RANGE=BLOCK_INTERACTION_RANGE;
 @Deprecated Attribute PLAYER_ENTITY_INTERACTION_RANGE=ENTITY_INTERACTION_RANGE;
 static Attribute[] values(){return new Attribute[]{ARMOR,ARMOR_TOUGHNESS,ATTACK_DAMAGE,ATTACK_KNOCKBACK,ATTACK_SPEED,BLOCK_BREAK_SPEED,BLOCK_INTERACTION_RANGE,BURNING_TIME,CAMERA_DISTANCE,EXPLOSION_KNOCKBACK_RESISTANCE,ENTITY_INTERACTION_RANGE,FALL_DAMAGE_MULTIPLIER,FLYING_SPEED,FOLLOW_RANGE,GRAVITY,JUMP_STRENGTH,KNOCKBACK_RESISTANCE,LUCK,MAX_ABSORPTION,MAX_HEALTH,MINING_EFFICIENCY,MOVEMENT_EFFICIENCY,MOVEMENT_SPEED,OXYGEN_BONUS,SAFE_FALL_DISTANCE,SCALE,SNEAKING_SPEED,SPAWN_REINFORCEMENTS,STEP_HEIGHT,SUBMERGED_MINING_SPEED,SWEEPING_DAMAGE_RATIO,TEMPT_RANGE,WATER_MOVEMENT_EFFICIENCY,WAYPOINT_TRANSMIT_RANGE,WAYPOINT_RECEIVE_RANGE};}
}
