export function defineOrder(sequelize) {
  return sequelize.define('Order', {}, { tableName: 'orders' });
}
